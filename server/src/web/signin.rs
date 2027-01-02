use super::{page, page_again, App, AppError, AuthSession, Page};
use crate::{
    account::{hash_password, password_problem, Credentials, SignInError, SHORTEST_PASSWORD},
    store::FirstSetup,
};
use askama::Template;
use axum::{
    extract::{Form, State},
    response::{IntoResponse, Redirect},
};
use serde::Deserialize;

#[derive(Template)]
#[template(path = "sign_in.html")]
struct SignInPage {
    email: String,
    problem: Option<String>,
}

pub async fn form(State(app): State<App>, session: AuthSession) -> Page {
    if session.user().await.is_some() {
        return Ok(Redirect::to("/devices").into_response());
    }
    if app.store.is_new().await? {
        return Ok(Redirect::to("/first-setup").into_response());
    }
    page(&SignInPage {
        email: String::new(),
        problem: None,
    })
}

#[derive(Deserialize)]
pub struct SignInForm {
    email: String,
    password: String,
}

pub async fn sign_in(session: AuthSession, Form(typed): Form<SignInForm>) -> Page {
    let email = typed.email.clone();
    let problem = match session
        .authenticate(Credentials {
            email: typed.email,
            password: typed.password,
        })
        .await
    {
        Ok(Some(person)) => {
            session.login(&person).await?;
            return Ok(Redirect::to("/devices").into_response());
        }
        Ok(None) => "The email or the password is not right.",
        Err(axum_login::Error::Backend(SignInError::TooManyTries)) => {
            "Too many failed tries for this email. Wait 15 minutes, then try again."
        }
        Err(error) => return Err(AppError::from(error)),
    };
    page_again(&SignInPage {
        email,
        problem: Some(problem.into()),
    })
}

pub async fn sign_out(session: AuthSession) -> Page {
    session.logout().await?;
    Ok(Redirect::to("/sign-in").into_response())
}

#[derive(Template)]
#[template(path = "first_setup.html")]
struct SetupPage {
    typed: SetupForm,
    problems: Vec<(&'static str, String)>,
    shortest: usize,
}

impl SetupPage {
    fn problem(&self, field: &str) -> Option<&str> {
        let found = self.problems.iter().find(|(name, _)| *name == field);
        found.map(|(_, problem)| problem.as_str())
    }
}

#[derive(Deserialize, Default)]
pub struct SetupForm {
    code: String,
    name: String,
    email: String,
    password: String,
    /// One lab on each line.
    labs: String,
}

pub async fn setup_form(State(app): State<App>) -> Page {
    if !app.store.is_new().await? {
        return Ok(Redirect::to("/sign-in").into_response());
    }
    page(&SetupPage {
        typed: SetupForm::default(),
        problems: vec![],
        shortest: SHORTEST_PASSWORD,
    })
}

pub async fn set_up(
    State(app): State<App>,
    session: AuthSession,
    Form(mut typed): Form<SetupForm>,
) -> Page {
    let Some(setup_code) = app.setup_code.as_deref() else {
        return Ok(Redirect::to("/sign-in").into_response());
    };
    for text in [&mut typed.code, &mut typed.name, &mut typed.email] {
        *text = text.trim().to_owned();
    }
    let mut labs: Vec<String> = Vec::new();
    for line in typed.labs.lines() {
        let lab = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if !lab.is_empty()
            && !labs
                .iter()
                .any(|known| known.to_lowercase() == lab.to_lowercase())
        {
            labs.push(lab);
        }
    }

    let mut problems = Vec::new();
    // The code is 24 random characters, so comparing it letter by letter gives
    // nothing useful away.
    if typed.code != setup_code {
        problems.push((
            "code",
            "This is not the code in the server's log.".to_owned(),
        ));
    }
    if typed.name.is_empty() {
        problems.push(("name", "Enter your name.".to_owned()));
    }
    if !typed.email.contains('@') {
        problems.push(("email", "Enter your email address.".to_owned()));
    }
    if let Some(problem) = password_problem(&typed.password) {
        problems.push(("password", problem));
    }
    if labs.is_empty() {
        problems.push(("labs", "Enter at least one lab.".to_owned()));
    }
    for (field, text) in [("name", &typed.name), ("email", &typed.email)]
        .into_iter()
        .chain(labs.iter().map(|lab| ("labs", lab)))
    {
        if text.chars().count() > 100 {
            problems.push((field, "Use at most 100 characters.".to_owned()));
        }
    }
    if !problems.is_empty() {
        // The password is never sent back to the page.
        typed.password.clear();
        return page_again(&SetupPage {
            typed,
            problems,
            shortest: SHORTEST_PASSWORD,
        });
    }

    let first = FirstSetup {
        name: typed.name,
        email: typed.email.clone(),
        password_hash: hash_password(typed.password).await?,
        labs,
    };
    if app.store.set_up(first).await? {
        if let Some(person) = app.store.person_by_email(&typed.email).await? {
            session.login(&person).await?;
        }
    }
    Ok(Redirect::to("/devices").into_response())
}
