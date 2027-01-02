//! Passwords, sign-in, and who is signed in.
use crate::store::Store;
use argon2::{
    password_hash::{phc::PasswordHash, PasswordHasher, PasswordVerifier},
    Argon2,
};
use axum_login::{AuthUser, AuthnBackend};
use std::{
    collections::HashMap,
    fmt,
    sync::{Arc, LazyLock, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::Semaphore;
use uuid::Uuid;
use workbench_records::Role;

pub const SHORTEST_PASSWORD: usize = 12;
const LONGEST_PASSWORD: usize = 200;

/// A person with an account.
#[derive(Clone)]
pub struct Person {
    pub id: Uuid,
    pub name: String,
    pub email: String,
    pub administrator: bool,
    /// What they are in each of their labs.
    pub labs: Vec<LabRole>,
    /// None until they have chosen a password.
    password_hash: Option<String>,
}

#[derive(Debug, Clone)]
pub struct LabRole {
    pub lab_id: Uuid,
    pub lab: String,
    pub role: Role,
}

impl fmt::Debug for Person {
    /// Leaves out the password's hash, which must not reach a log.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Person")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl Person {
    pub fn new(
        id: Uuid,
        name: String,
        email: String,
        administrator: bool,
        labs: Vec<LabRole>,
        password_hash: Option<String>,
    ) -> Self {
        Self {
            id,
            name,
            email,
            administrator,
            labs,
            password_hash,
        }
    }

    /// Whether the person may add and change a lab's devices.
    pub fn manages(&self, lab_id: Uuid) -> bool {
        self.administrator
            || self
                .labs
                .iter()
                .any(|lab| lab.lab_id == lab_id && lab.role.manages_devices())
    }

    /// Whether the person may change who another person is and how they sign
    /// in. A lab manager may, for the people who are in their labs alone:
    /// otherwise they could take over an account that reaches further than
    /// their own.
    pub fn manages_account(&self, other: &Person) -> bool {
        self.administrator
            || (!other.administrator
                && !other.labs.is_empty()
                && other.labs.iter().all(|lab| self.manages(lab.lab_id)))
    }

    /// Whether the person manages any lab, and so may add devices and people.
    pub fn manages_any(&self) -> bool {
        self.administrator || self.labs.iter().any(|lab| lab.role.manages_devices())
    }
}

impl AuthUser for Person {
    type Id = Uuid;

    fn id(&self) -> Uuid {
        self.id
    }

    /// A new password signs the person out everywhere.
    fn session_auth_hash(&self) -> &[u8] {
        self.password_hash.as_deref().unwrap_or_default().as_bytes()
    }
}

/// What a person types to sign in.
#[derive(Clone)]
pub struct Credentials {
    pub email: String,
    pub password: String,
}

/// Why a password cannot be used.
pub fn password_problem(password: &str) -> Option<String> {
    let length = password.chars().count();
    if length < SHORTEST_PASSWORD {
        Some(format!("Use at least {SHORTEST_PASSWORD} characters."))
    } else if length > LONGEST_PASSWORD {
        Some(format!("Use at most {LONGEST_PASSWORD} characters."))
    } else {
        None
    }
}

/// Checking a password takes memory and time on purpose, so only a few are
/// checked at once.
static CHECKS: Semaphore = Semaphore::const_new(2);

async fn slowly<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> anyhow::Result<T> {
    let _turn = CHECKS.acquire().await?;
    Ok(tokio::task::spawn_blocking(work).await?)
}

/// The text to store instead of a password.
pub async fn hash_password(password: String) -> anyhow::Result<String> {
    slowly(move || {
        Argon2::default()
            .hash_password(password.as_bytes())
            .map(|hash| hash.to_string())
            .map_err(|error| anyhow::anyhow!("could not hash the password: {error}"))
    })
    .await?
}

/// Whether a password fits a stored hash. With no hash, as for an email that
/// has no account, it takes as long as with one, so that the time taken does
/// not tell which emails have an account.
async fn password_fits(password: String, hash: Option<String>) -> anyhow::Result<bool> {
    static NO_ACCOUNT: LazyLock<Option<String>> = LazyLock::new(|| {
        let hash = Argon2::default().hash_password(b"no account has this password");
        hash.ok().map(|hash| hash.to_string())
    });
    slowly(move || {
        let known = hash.is_some();
        let Some(hash) = hash.or_else(|| NO_ACCOUNT.clone()) else {
            return false;
        };
        let fits = PasswordHash::new(&hash).is_ok_and(|hash| {
            Argon2::default()
                .verify_password(password.as_bytes(), &hash)
                .is_ok()
        });
        fits && known
    })
    .await
}

/// A random password, for a person who has forgotten theirs. It also serves
/// as the secret part of a link.
pub fn random_password() -> anyhow::Result<String> {
    const LETTERS: &[u8; 32] = b"abcdefghjkmnpqrstuvwxyz23456789-";
    let mut random = [0u8; 24];
    getrandom::fill(&mut random)?;
    Ok(random
        .iter()
        .map(|b| LETTERS[usize::from(b % 31)] as char)
        .collect())
}

/// Counts failed sign-ins for each email, and stops guessing after a few.
#[derive(Debug, Default, Clone)]
pub struct Attempts(Arc<Mutex<HashMap<String, (u32, Instant)>>>);

impl Attempts {
    const MOST: u32 = 10;
    pub const WAIT: Duration = Duration::from_secs(15 * 60);
    /// The most emails to remember. Beyond it, the oldest is forgotten.
    const REMEMBERED: usize = 10_000;

    /// Counts a try, and says whether it may go ahead. A try is counted before
    /// the password is checked, so that many at once cannot slip through.
    fn allow(&self, email: &str, now: Instant) -> bool {
        let mut tries = self.0.lock().unwrap_or_else(|broken| broken.into_inner());
        tries.retain(|_, (_, since)| now.duration_since(*since) < Self::WAIT);
        if tries.len() >= Self::REMEMBERED && !tries.contains_key(email) {
            let oldest = tries.iter().min_by_key(|(_, (_, since))| *since);
            if let Some(oldest) = oldest.map(|(email, _)| email.clone()) {
                tries.remove(&oldest);
            }
        }
        let (count, _) = tries.entry(email.to_owned()).or_insert((0, now));
        *count += 1;
        *count <= Self::MOST
    }

    fn forget(&self, email: &str) {
        let mut tries = self.0.lock().unwrap_or_else(|broken| broken.into_inner());
        tries.remove(email);
    }
}

/// Checks sign-ins against the accounts in the database.
#[derive(Debug, Clone)]
pub struct Accounts {
    pub store: Store,
    attempts: Attempts,
}

impl Accounts {
    pub fn new(store: Store) -> Self {
        Self {
            store,
            attempts: Attempts::default(),
        }
    }
}

/// Why a sign-in could not be checked.
#[derive(Debug)]
pub enum SignInError {
    TooManyTries,
    Failed(anyhow::Error),
}

impl fmt::Display for SignInError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooManyTries => f.write_str("too many failed sign-ins"),
            Self::Failed(error) => write!(f, "{error:#}"),
        }
    }
}

impl std::error::Error for SignInError {}

impl AuthnBackend for Accounts {
    type User = Person;
    type Credentials = Credentials;
    type Error = SignInError;

    async fn authenticate(&self, typed: Credentials) -> Result<Option<Person>, SignInError> {
        let email = typed.email.trim().to_lowercase();
        if email.chars().count() > 200 || typed.password.chars().count() > LONGEST_PASSWORD {
            return Ok(None);
        }
        if !self.attempts.allow(&email, Instant::now()) {
            return Err(SignInError::TooManyTries);
        }
        let person = self
            .store
            .person_by_email(&email)
            .await
            .map_err(SignInError::Failed)?;
        let hash = person
            .as_ref()
            .and_then(|person| person.password_hash.clone());
        let fits = password_fits(typed.password, hash)
            .await
            .map_err(SignInError::Failed)?;
        if fits {
            self.attempts.forget(&email);
        }
        Ok(person.filter(|_| fits))
    }

    async fn get_user(&self, id: &Uuid) -> Result<Option<Person>, SignInError> {
        self.store.person(*id).await.map_err(SignInError::Failed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guessing_stops_and_then_starts_again() {
        let attempts = Attempts::default();
        let start = Instant::now();
        for _ in 0..Attempts::MOST {
            assert!(attempts.allow("a@example.org", start));
        }
        assert!(!attempts.allow("a@example.org", start));
        assert!(attempts.allow("b@example.org", start));
        assert!(attempts.allow("a@example.org", start + Attempts::WAIT));
    }

    #[test]
    fn a_right_password_clears_the_count() {
        let attempts = Attempts::default();
        let now = Instant::now();
        for _ in 0..50 {
            assert!(attempts.allow("a@example.org", now));
            attempts.forget("a@example.org");
        }
    }

    #[tokio::test]
    async fn a_password_fits_only_its_own_hash() {
        let password = random_password().unwrap();
        assert_eq!(password_problem(&password), None);
        let hash = hash_password(password.clone()).await.unwrap();
        assert!(hash.starts_with("$argon2id$"));
        assert!(password_fits(password.clone(), Some(hash.clone()))
            .await
            .unwrap());
        assert!(!password_fits(format!("{password}x"), Some(hash))
            .await
            .unwrap());
        assert!(!password_fits("no account has this password".into(), None)
            .await
            .unwrap());
    }

    #[test]
    fn a_person_in_a_log_shows_no_password_hash() {
        let person = Person::new(
            Uuid::new_v4(),
            "Ada".into(),
            "ada@example.org".into(),
            false,
            vec![],
            Some("$argon2id$hash".into()),
        );
        assert!(!format!("{person:?}").contains("argon2"));
    }
}
