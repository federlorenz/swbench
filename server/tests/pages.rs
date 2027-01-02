//! The pages against a real database. Each test makes a database of its own
//! and removes it at the end.
//!
//! `WORKBENCH_TEST_DATABASE_URL` names a PostgreSQL server to use, such as
//! `postgres://postgres@localhost`. Without it these tests do nothing, so that
//! the other tests still run on a computer with no database.
use axum::{
    body::Body,
    http::{header, Request, StatusCode},
    Router,
};
use http_body_util::BodyExt;
use sqlx::{Connection, Executor, PgConnection, PgPool};
use std::future::Future;
use tower::ServiceExt;
use tower_sessions_sqlx_store::PostgresStore;
use uuid::Uuid;
use workbench_server::{
    account::{hash_password, random_password},
    config::Config,
    store::Store,
    web::{self, App},
};

const CODE: &str = "the-setup-code";

struct Server {
    router: Router,
    pool: PgPool,
}

/// A browser: it keeps one cookie.
#[derive(Default, Clone)]
struct Browser(Option<String>);

struct Answer {
    status: StatusCode,
    to: String,
    cookie: String,
    text: String,
}

/// Runs a test on a server with an empty database.
fn with_server<F: Future<Output = ()>>(address: &str, test: impl FnOnce(Server) -> F) {
    let Ok(base) = std::env::var("WORKBENCH_TEST_DATABASE_URL") else {
        eprintln!("skipped: WORKBENCH_TEST_DATABASE_URL is not set");
        return;
    };
    let base = base.trim_end_matches('/');
    let name = format!("workbench_test_{}", Uuid::new_v4().simple());
    let run = async {
        let mut admin = PgConnection::connect(&format!("{base}/postgres"))
            .await
            .unwrap();
        admin
            .execute(sqlx::AssertSqlSafe(format!("CREATE DATABASE {name}")))
            .await
            .unwrap();
        let store = Store::open(&format!("{base}/{name}")).await.unwrap();
        let sessions = PostgresStore::new(store.pool.clone());
        sessions.migrate().await.unwrap();
        let config = Config {
            database_url: String::new(),
            listen: ([127, 0, 0, 1], 0).into(),
            address: address.into(),
        };
        let pool = store.pool.clone();
        let app = App {
            store,
            setup_code: Some(CODE.into()),
            address: address.into(),
        };
        let router = web::router(&config, app, sessions);
        test(Server {
            router,
            pool: pool.clone(),
        })
        .await;
        pool.close().await;
        admin
            .execute(sqlx::AssertSqlSafe(format!(
                "DROP DATABASE {name} WITH (FORCE)"
            )))
            .await
            .unwrap();
    };
    tokio::runtime::Runtime::new().unwrap().block_on(run);
}

const HTTP: &str = "http://localhost:8080";

impl Server {
    async fn send(&self, browser: &mut Browser, request: Request<Body>) -> Answer {
        let (mut parts, body) = request.into_parts();
        if let Some(cookie) = &browser.0 {
            parts
                .headers
                .insert(header::COOKIE, cookie.parse().unwrap());
        }
        let request = Request::from_parts(parts, body);
        let response = self.router.clone().oneshot(request).await.unwrap();
        let header = |name| {
            let value = response.headers().get(name);
            value
                .map(|value| value.to_str().unwrap().to_owned())
                .unwrap_or_default()
        };
        let (status, to, cookie) = (
            response.status(),
            header(header::LOCATION),
            header(header::SET_COOKIE),
        );
        if !cookie.is_empty() {
            browser.0 = Some(cookie.split(';').next().unwrap().to_owned());
        }
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        Answer {
            status,
            to,
            cookie,
            text: String::from_utf8_lossy(&bytes).into_owned(),
        }
    }

    async fn get(&self, browser: &mut Browser, path: &str) -> Answer {
        let request = Request::get(path).body(Body::empty()).unwrap();
        self.send(browser, request).await
    }

    async fn post(&self, browser: &mut Browser, path: &str, form: &[(&str, &str)]) -> Answer {
        self.post_from(browser, path, form, "same-origin").await
    }

    async fn post_from(
        &self,
        browser: &mut Browser,
        path: &str,
        form: &[(&str, &str)],
        site: &str,
    ) -> Answer {
        let encode = |text: &str| -> String {
            text.bytes()
                .map(|b| match b {
                    b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' => (b as char).to_string(),
                    _ => format!("%{b:02X}"),
                })
                .collect()
        };
        let body: Vec<String> = form
            .iter()
            .map(|(name, value)| format!("{name}={}", encode(value)))
            .collect();
        let request = Request::post(path)
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header("sec-fetch-site", site)
            .body(Body::from(body.join("&")))
            .unwrap();
        self.send(browser, request).await
    }

    /// Sets the server up with two labs, and returns the administrator.
    async fn set_up(&self) -> Browser {
        let mut browser = Browser::default();
        let password = random_password().unwrap();
        let form = setup_form(CODE, &password);
        let answer = self.post(&mut browser, "/first-setup", &form).await;
        assert_eq!(
            (answer.status, answer.to.as_str()),
            (StatusCode::SEE_OTHER, "/devices")
        );
        browser
    }

    async fn lab(&self, name: &str) -> String {
        let id: Uuid = sqlx::query_scalar("SELECT id FROM lab WHERE name = $1")
            .bind(name)
            .fetch_one(&self.pool)
            .await
            .unwrap();
        id.to_string()
    }

    /// Adds a person to a lab, and returns them signed in.
    async fn person(&self, email: &str, lab: &str, role: &str) -> Browser {
        let password = random_password().unwrap();
        let id = Uuid::new_v4();
        sqlx::query("INSERT INTO person (id, name, email, password_hash) VALUES ($1, $2, $2, $3)")
            .bind(id)
            .bind(email)
            .bind(hash_password(password.clone()).await.unwrap())
            .execute(&self.pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO lab_person SELECT id, $1, $2 FROM lab WHERE name = $3")
            .bind(id)
            .bind(role)
            .bind(lab)
            .execute(&self.pool)
            .await
            .unwrap();
        let mut browser = Browser::default();
        let answer = self.sign_in(&mut browser, email, &password).await;
        assert_eq!(answer.to, "/devices");
        browser
    }

    async fn sign_in(&self, browser: &mut Browser, email: &str, password: &str) -> Answer {
        self.post(
            browser,
            "/sign-in",
            &[("email", email), ("password", password)],
        )
        .await
    }

    /// Registers a device and returns its permanent ID.
    async fn register(&self, browser: &mut Browser, lab: &str, name: &str, serial: &str) -> String {
        let lab = self.lab(lab).await;
        let answer = self
            .post(browser, "/devices", &device(&lab, name, serial))
            .await;
        assert_eq!(answer.status, StatusCode::SEE_OTHER, "{}", answer.text);
        let code = answer.to.strip_prefix("/devices/").unwrap();
        code.strip_suffix("?new=1").unwrap().to_owned()
    }
}

fn setup_form<'a>(code: &'a str, password: &'a str) -> [(&'a str, &'a str); 5] {
    [
        ("code", code),
        ("name", "Ada"),
        ("email", "Ada@example.org"),
        ("password", password),
        ("labs", "Lab A\r\n\r\n Lab  B \r\nlab a"),
    ]
}

fn device<'a>(lab: &'a str, name: &'a str, serial: &'a str) -> [(&'a str, &'a str); 7] {
    [
        ("kind", "logger"),
        ("name", name),
        ("maker", "Own design"),
        ("model", "One-case logger"),
        ("serial", serial),
        ("lab", lab),
        ("then", "show"),
    ]
}

#[test]
fn a_new_server_is_set_up_once_with_its_code() {
    with_server(HTTP, |server| async move {
        let mut browser = Browser::default();
        assert_eq!(server.get(&mut browser, "/devices").await.to, "/sign-in");
        assert_eq!(
            server.get(&mut browser, "/sign-in").await.to,
            "/first-setup"
        );

        let password = random_password().unwrap();
        let wrong = server
            .post(
                &mut browser,
                "/first-setup",
                &setup_form("a guess", &password),
            )
            .await;
        assert_eq!(wrong.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(wrong.text.contains("This is not the code"));
        assert!(
            !wrong.text.contains(&password),
            "the page shows the password"
        );
        let short = server
            .post(&mut browser, "/first-setup", &setup_form(CODE, "short"))
            .await;
        assert!(short.text.contains("Use at least 12 characters."));

        let mut admin = server.set_up().await;
        let list = server.get(&mut admin, "/devices").await;
        assert!(list.text.contains("No devices yet.") && list.text.contains("Administrator"));
        let labs: Vec<String> = sqlx::query_scalar("SELECT name FROM lab ORDER BY name")
            .fetch_all(&server.pool)
            .await
            .unwrap();
        assert_eq!(labs, ["Lab A", "Lab B"]);

        // The page is closed now, even with the right code.
        assert_eq!(
            server.get(&mut browser, "/first-setup").await.to,
            "/sign-in"
        );
        server
            .post(&mut browser, "/first-setup", &setup_form(CODE, &password))
            .await;
        assert_eq!(server.get(&mut browser, "/devices").await.to, "/sign-in");
        let people: i64 = sqlx::query_scalar("SELECT count(*) FROM person")
            .fetch_one(&server.pool)
            .await
            .unwrap();
        assert_eq!(people, 1);
    });
}

#[test]
fn signing_in_and_out() {
    with_server("https://lab.example.org", |server| async move {
        server.set_up().await;
        let password = random_password().unwrap();
        let store = Store {
            pool: server.pool.clone(),
        };
        let hash = hash_password(password.clone()).await.unwrap();
        store.set_password("ADA@example.org", &hash).await.unwrap();

        let mut browser = Browser::default();
        let wrong = server
            .sign_in(&mut browser, "ada@example.org", "not the password")
            .await;
        let nobody = server
            .sign_in(&mut browser, "bob@example.org", "not the password")
            .await;
        for answer in [&wrong, &nobody] {
            assert_eq!(answer.status, StatusCode::UNPROCESSABLE_ENTITY);
            assert!(answer
                .text
                .contains("The email or the password is not right."));
            assert!(answer.cookie.is_empty());
        }

        let right = server
            .sign_in(&mut browser, " ada@EXAMPLE.org ", &password)
            .await;
        assert_eq!(right.to, "/devices");
        for part in ["HttpOnly", "Secure", "SameSite=Lax"] {
            assert!(right.cookie.contains(part), "the cookie has no {part}");
        }
        assert_eq!(
            server.get(&mut browser, "/devices").await.status,
            StatusCode::OK
        );

        // The old cookie is worth nothing after signing out.
        let mut copy = browser.clone();
        server.post(&mut browser, "/sign-out", &[]).await;
        assert_eq!(server.get(&mut copy, "/devices").await.to, "/sign-in");

        // A new password signs out the browsers that had the old one.
        let mut browser = Browser::default();
        server
            .sign_in(&mut browser, "ada@example.org", &password)
            .await;
        let hash = hash_password(random_password().unwrap()).await.unwrap();
        store.set_password("ada@example.org", &hash).await.unwrap();
        assert_eq!(server.get(&mut browser, "/devices").await.to, "/sign-in");

        // A person who is switched off is signed out, and cannot come back.
        let hash = hash_password(password.clone()).await.unwrap();
        store.set_password("ada@example.org", &hash).await.unwrap();
        server
            .sign_in(&mut browser, "ada@example.org", &password)
            .await;
        assert_eq!(
            server.get(&mut browser, "/devices").await.status,
            StatusCode::OK
        );
        sqlx::query("UPDATE person SET active = false")
            .execute(&server.pool)
            .await
            .unwrap();
        assert_eq!(server.get(&mut browser, "/devices").await.to, "/sign-in");
        let gone = server
            .sign_in(&mut browser, "ada@example.org", &password)
            .await;
        assert_eq!(gone.status, StatusCode::UNPROCESSABLE_ENTITY);
    });
}

#[test]
fn guessing_a_password_is_stopped() {
    with_server(HTTP, |server| async move {
        server.set_up().await;
        let password = random_password().unwrap();
        let store = Store {
            pool: server.pool.clone(),
        };
        store
            .set_password(
                "ada@example.org",
                &hash_password(password.clone()).await.unwrap(),
            )
            .await
            .unwrap();
        let mut browser = Browser::default();
        for _ in 0..10 {
            server
                .sign_in(&mut browser, "ada@example.org", "a guess at it")
                .await;
        }
        let answer = server
            .sign_in(&mut browser, "Ada@example.org", &password)
            .await;
        assert!(answer.text.contains("Too many failed tries"));
        assert_eq!(server.get(&mut browser, "/devices").await.to, "/sign-in");
    });
}

#[test]
fn no_page_opens_without_an_account() {
    with_server(HTTP, |server| async move {
        let mut admin = server.set_up().await;
        let code = server
            .register(&mut admin, "Lab A", "Logger 014", "1")
            .await;
        let paths = ["/", "/devices", "/devices/new", "/calibrations", "/setup"]
            .map(String::from)
            .into_iter()
            .chain([
                format!("/devices/{code}"),
                format!("/devices/{code}/edit"),
                format!("/devices/{code}/label"),
            ]);
        for path in paths {
            let answer = server.get(&mut Browser::default(), &path).await;
            assert_eq!(
                (answer.to.as_str(), answer.text.as_str()),
                ("/sign-in", ""),
                "{path}"
            );
        }
        for path in [
            "/devices".to_owned(),
            format!("/devices/{code}"),
            "/sign-out".to_owned(),
        ] {
            let answer = server.post(&mut Browser::default(), &path, &[]).await;
            assert_eq!(answer.to, "/sign-in", "{path}");
        }
        assert_eq!(
            server.get(&mut Browser::default(), "/health").await.text,
            "ok"
        );
        assert_eq!(
            server.get(&mut admin, "/nowhere").await.status,
            StatusCode::NOT_FOUND
        );
    });
}

#[test]
fn another_site_cannot_send_a_form() {
    with_server(HTTP, |server| async move {
        let mut admin = server.set_up().await;
        let lab = server.lab("Lab A").await;
        let form = device(&lab, "Logger 014", "1");
        for site in ["cross-site", "same-site", "none"] {
            let answer = server.post_from(&mut admin, "/devices", &form, site).await;
            assert_eq!(answer.status, StatusCode::FORBIDDEN, "{site}");
        }
        // Without that header, the address the form came from decides.
        for (origin, status) in [
            (Some("http://evil.example"), StatusCode::FORBIDDEN),
            (None, StatusCode::FORBIDDEN),
            (Some("http://localhost:8080"), StatusCode::SEE_OTHER),
        ] {
            let mut request = Request::post("/sign-out").header(header::HOST, "localhost:8080");
            if let Some(origin) = origin {
                request = request.header(header::ORIGIN, origin);
            }
            let answer = server
                .send(&mut admin, request.body(Body::empty()).unwrap())
                .await;
            assert_eq!(answer.status, status, "{origin:?}");
        }
    });
}

#[test]
fn everybody_sees_devices_and_only_their_managers_change_them() {
    with_server(HTTP, |server| async move {
        let mut admin = server.set_up().await;
        let mut manager = server
            .person("manager@example.org", "Lab A", "lab_manager")
            .await;
        let mut member = server.person("member@example.org", "Lab A", "member").await;
        let ours = server
            .register(&mut manager, "Lab A", "Logger 014", "1")
            .await;
        let theirs = server.register(&mut admin, "Lab B", "UPAS 07", "2").await;
        let (lab_a, lab_b) = (server.lab("Lab A").await, server.lab("Lab B").await);

        for browser in [&mut manager, &mut member] {
            let list = server.get(browser, "/devices").await.text;
            assert!(list.contains("Logger 014") && list.contains("UPAS 07"));
            assert_eq!(
                server
                    .get(browser, &format!("/devices/{theirs}"))
                    .await
                    .status,
                StatusCode::OK
            );
            // Lab B's devices are out of reach of both, whatever the page shows.
            let form = device(&lab_b, "UPAS 08", "3");
            let refused = server.post(browser, "/devices", &form).await;
            assert_eq!(refused.status, StatusCode::FORBIDDEN);
            let edit = server
                .post(browser, &format!("/devices/{theirs}"), &form)
                .await;
            assert_eq!(edit.status, StatusCode::FORBIDDEN);
            let form = server
                .get(browser, &format!("/devices/{theirs}/edit"))
                .await;
            assert_eq!(form.status, StatusCode::FORBIDDEN);
        }

        let list = server.get(&mut manager, "/devices").await.text;
        assert!(list.contains("You can change only Lab A&#39;s."), "{list}");
        let form = server.get(&mut manager, "/devices/new").await.text;
        assert!(form.contains(&lab_a) && !form.contains(&lab_b));

        assert!(!server
            .get(&mut member, "/devices")
            .await
            .text
            .contains("Register a device"));
        assert_eq!(
            server.get(&mut member, "/devices/new").await.status,
            StatusCode::FORBIDDEN
        );
        let form = device(&lab_a, "Logger 015", "4");
        assert_eq!(
            server.post(&mut member, "/devices", &form).await.status,
            StatusCode::FORBIDDEN
        );
        let page = server
            .get(&mut member, &format!("/devices/{ours}"))
            .await
            .text;
        assert!(!page.contains("Edit details") && page.contains("Print label"));
    });
}

#[test]
fn a_registered_device_is_found_and_has_a_label() {
    with_server(HTTP, |server| async move {
        let mut admin = server.set_up().await;
        let code = server
            .register(&mut admin, "Lab A", " Logger  014 ", "LG_100%")
            .await;
        server
            .register(&mut admin, "Lab B", "Lascar 22", "LC-88122")
            .await;

        let plain = code.replace('-', "").to_lowercase();
        for search in [
            "logger%20014",
            "LG_100%25",
            "%25",
            "one-case",
            "lab%20a",
            &code,
            &plain,
        ] {
            let list = server
                .get(&mut admin, &format!("/devices?q={search}"))
                .await
                .text;
            assert!(list.contains("Logger 014"), "{search} finds nothing");
            assert_eq!(list.contains("Lascar 22"), search == "one-case", "{search}");
        }
        let none = server.get(&mut admin, "/devices?q=nothing").await.text;
        assert!(none.contains("No device matches."));

        let label = server
            .get(&mut admin, &format!("/devices/{plain}/label"))
            .await
            .text;
        for text in ["Logger 014", "LG_100%", "Lab A", &code, "<path d=\"M4 4h7"] {
            assert!(label.contains(text), "the label has no {text}");
        }
        assert!(
            !label.contains("data-print>"),
            "the label prints without being asked"
        );

        // An ID with a typing mistake opens no device.
        let last = if code.ends_with('2') { '3' } else { '2' };
        let wrong = format!("/devices/{}{last}", &code[..code.len() - 1]);
        assert_eq!(
            server.get(&mut admin, &wrong).await.status,
            StatusCode::NOT_FOUND
        );
    });
}

#[test]
fn a_device_is_not_registered_twice() {
    with_server(HTTP, |server| async move {
        let mut admin = server.set_up().await;
        let (lab_a, lab_b) = (server.lab("Lab A").await, server.lab("Lab B").await);

        // The same form sent many times at once, as by an impatient double click.
        let form = device(&lab_a, "Logger 014", "LG-14");
        let (mut one, mut two, mut three) = (admin.clone(), admin.clone(), admin.clone());
        let answers = tokio::join!(
            server.post(&mut one, "/devices", &form),
            server.post(&mut two, "/devices", &form),
            server.post(&mut three, "/devices", &form),
        );
        let saved = [&answers.0, &answers.1, &answers.2]
            .iter()
            .filter(|answer| answer.status == StatusCode::SEE_OTHER)
            .count();
        assert_eq!(saved, 1);

        let same_name = server
            .post(
                &mut admin,
                "/devices",
                &device(&lab_a, "LOGGER 014", "LG-15"),
            )
            .await;
        assert!(same_name
            .text
            .contains("Lab A already has a device with this name."));
        assert!(
            same_name.text.contains("LG-15"),
            "the form lost what was typed"
        );
        let same_serial = server
            .post(
                &mut admin,
                "/devices",
                &device(&lab_b, "Logger 99", "lg-14"),
            )
            .await;
        assert!(same_serial
            .text
            .contains("Logger 014 of Lab A has the same maker"));

        // Another lab may use the name, and a serial number may be missing.
        server.register(&mut admin, "Lab B", "Logger 014", "").await;
        server.register(&mut admin, "Lab B", "Logger 015", "").await;
        let nameless = server
            .post(&mut admin, "/devices", &device(&lab_a, "  ", ""))
            .await;
        assert!(nameless.text.contains("Enter a name for the label."));
    });
}

#[test]
fn every_change_is_kept_with_its_reason() {
    with_server(HTTP, |server| async move {
        let mut admin = server.set_up().await;
        let code = server
            .register(&mut admin, "Lab A", "Logger 014", "1")
            .await;
        let path = format!("/devices/{code}");
        let edit = |version: &'static str, name: &'static str, why: &'static str| {
            [
                ("kind", "logger"),
                ("name", name),
                ("maker", "Own design"),
                ("model", ""),
                ("serial", "1"),
                ("version", version),
                ("why", why),
            ]
        };
        let no_reason = server
            .post(&mut admin, &path, &edit("1", "Logger 14", " "))
            .await;
        assert!(no_reason.text.contains("Say why"));
        let saved = server
            .post(&mut admin, &path, &edit("1", "Logger 14", "New numbering"))
            .await;
        assert_eq!(saved.to, path, "{}", saved.text);

        // Somebody who still has the first version open overwrites nothing.
        let late = server
            .post(&mut admin, &path, &edit("1", "Logger XIV", "I like it"))
            .await;
        assert!(late.text.contains("Somebody else changed this device"));

        let page = server.get(&mut admin, &path).await.text;
        for text in [
            "Name changed from Logger 014 to Logger 14",
            "Model changed from One-case logger to nothing",
            "Reason: New numbering",
            "Registered",
        ] {
            assert!(page.contains(text), "the history has no: {text}");
        }
        assert!(
            page.contains(&code)
                && !page.contains("Logger XIV")
                && !page.contains("Serial number changed")
        );

        // Nor can the history or the permanent ID be changed in the database.
        for statement in [
            "UPDATE change SET why = ''",
            "DELETE FROM change",
            "TRUNCATE change",
            "DELETE FROM device",
            "UPDATE device SET code = 'WB-1111-1111'",
        ] {
            assert!(server.pool.execute(statement).await.is_err(), "{statement}");
        }
    });
}

#[test]
fn what_people_type_is_shown_as_text() {
    with_server(HTTP, |server| async move {
        let mut admin = server.set_up().await;
        let code = server
            .register(&mut admin, "Lab A", "<script>x</script>", "\"><img src=x>")
            .await;
        for path in [
            "/devices".to_owned(),
            "/devices?q=%3Cscript%3E".to_owned(),
            format!("/devices/{code}"),
            format!("/devices/{code}/edit"),
            format!("/devices/{code}/label"),
        ] {
            let text = server.get(&mut admin, &path).await.text;
            assert!(
                !text.contains("<script>x") && !text.contains("<img"),
                "{path}"
            );
        }
    });
}

impl Server {
    /// Adds a person through the page, and returns their link's path.
    async fn invite(&self, by: &mut Browser, name: &str, roles: &[(&str, &str)]) -> String {
        let email = format!("{name}@example.org");
        let mut form = vec![
            ("name".to_owned(), name),
            ("email".to_owned(), email.as_str()),
        ];
        for (lab, role) in roles {
            form.push((format!("role_{}", self.lab(lab).await), role));
        }
        let form: Vec<(&str, &str)> = form
            .iter()
            .map(|(key, value)| (key.as_str(), *value))
            .collect();
        let answer = self.post(by, "/people", &form).await;
        assert_eq!(answer.status, StatusCode::OK, "{}", answer.text);
        link(&answer.text)
    }

    /// Opens a link and chooses a password with it.
    async fn join(&self, link: &str) -> Browser {
        let mut browser = Browser::default();
        let password = random_password().unwrap();
        let answer = self
            .post(&mut browser, link, &[("password", &password)])
            .await;
        assert_eq!(answer.to, "/devices", "{}", answer.text);
        browser
    }

    async fn works(&self, link: &str) -> bool {
        self.get(&mut Browser::default(), link).await.status == StatusCode::OK
    }

    async fn page_of(&self, email: &str) -> String {
        let id: Uuid = sqlx::query_scalar("SELECT id FROM person WHERE lower(email) = lower($1)")
            .bind(email)
            .fetch_one(&self.pool)
            .await
            .unwrap();
        format!("/people/{id}")
    }

    async fn signed_in(&self, browser: &mut Browser) -> bool {
        self.get(browser, "/devices").await.status == StatusCode::OK
    }

    /// Sends the form of a person's page with these changes to what it holds.
    async fn change(&self, by: &mut Browser, email: &str, changes: &[(&str, &str)]) -> Answer {
        let path = self.page_of(email).await;
        let row: (String, String, bool, bool, i32) = sqlx::query_as(
            "SELECT name, email, administrator, active, version FROM person WHERE lower(email) = lower($1)",
        )
        .bind(email)
        .fetch_one(&self.pool)
        .await
        .unwrap();
        let roles: Vec<(Uuid, String)> = sqlx::query_as(
            "SELECT lab_id, role FROM lab_person JOIN person ON id = person_id WHERE lower(email) = lower($1)",
        )
        .bind(email)
        .fetch_all(&self.pool)
        .await
        .unwrap();
        let mut form: std::collections::BTreeMap<String, String> = [
            ("name", row.0),
            ("email", row.1),
            ("version", row.4.to_string()),
            ("why", "A test".to_owned()),
        ]
        .map(|(key, value)| (key.to_owned(), value))
        .into();
        form.extend(
            roles
                .into_iter()
                .map(|(lab, role)| (format!("role_{lab}"), role)),
        );
        for (key, on) in [("administrator", row.2), ("active", row.3)] {
            if on {
                form.insert(key.to_owned(), "yes".to_owned());
            }
        }
        for (key, value) in changes {
            if *value == "off" {
                form.remove(*key);
            } else {
                form.insert((*key).to_owned(), (*value).to_owned());
            }
        }
        let form: Vec<(&str, &str)> = form
            .iter()
            .map(|(key, value)| (key.as_str(), value.as_str()))
            .collect();
        self.post(by, &path, &form).await
    }
}

fn link(page: &str) -> String {
    let start = page.find("/welcome/").expect("the page shows a link");
    page[start..].split('"').next().unwrap().to_owned()
}

#[test]
fn a_person_joins_with_a_link_that_works_once() {
    with_server(HTTP, |server| async move {
        let mut admin = server.set_up().await;
        let invitation = server
            .invite(&mut admin, "bob", &[("Lab A", "member")])
            .await;
        let setup = server.get(&mut admin, "/setup").await.text;
        assert!(setup.contains("Invited") && setup.contains("Member, Lab A"));

        // The database holds no copy of the link.
        let secret = invitation.strip_prefix("/welcome/").unwrap();
        let kept: String = sqlx::query_scalar("SELECT sign_in_link::text FROM sign_in_link")
            .fetch_one(&server.pool)
            .await
            .unwrap();
        assert!(!kept.contains(secret));

        // Looking at it, as a messaging app does for a preview, uses nothing up.
        assert!(server.works(&invitation).await && server.works(&invitation).await);
        let short = server
            .post(
                &mut Browser::default(),
                &invitation,
                &[("password", "short")],
            )
            .await;
        assert!(short.text.contains("Use at least 12 characters."));
        let mut bob = server.join(&invitation).await;
        assert!(server.signed_in(&mut bob).await);
        assert!(!server.works(&invitation).await);
        let again = server
            .post(
                &mut Browser::default(),
                &invitation,
                &[("password", "another password")],
            )
            .await;
        assert!(again.text.contains("This link no longer works"));

        // A newer link replaces the one before it, and its password the old one.
        let path = format!("{}/link", server.page_of("bob@example.org").await);
        let first = link(&server.post(&mut admin, &path, &[]).await.text);
        let second = link(&server.post(&mut admin, &path, &[]).await.text);
        assert!(!server.works(&first).await && server.works(&second).await);
        assert!(server.signed_in(&mut bob).await);
        // It is opened in the browser of somebody else, who is signed out.
        let password = random_password().unwrap();
        server
            .post(&mut admin, &second, &[("password", &password)])
            .await;
        assert!(server
            .get(&mut admin, "/devices")
            .await
            .text
            .contains("<div>bob</div>"));
        assert!(!server.signed_in(&mut bob).await);

        let mut admin = server
            .person("boss@example.org", "Lab A", "lab_manager")
            .await;
        let late = server
            .invite(&mut admin, "carol", &[("Lab A", "member")])
            .await;
        sqlx::query("UPDATE sign_in_link SET expires_at = now() - interval '1 second'")
            .execute(&server.pool)
            .await
            .unwrap();
        assert!(!server.works(&late).await);
        assert!(server
            .get(&mut admin, "/setup")
            .await
            .text
            .contains("Needs a new link"));
    });
}

#[test]
fn a_known_email_gets_no_second_account() {
    with_server(HTTP, |server| async move {
        let mut admin = server.set_up().await;
        server
            .invite(&mut admin, "bob", &[("Lab A", "member")])
            .await;
        let role = format!("role_{}", server.lab("Lab B").await);
        let form = [
            ("name", "Robert"),
            ("email", "BOB@example.org"),
            (role.as_str(), "member"),
        ];
        let answer = server.post(&mut admin, "/people", &form).await;
        assert!(answer.text.contains("bob already has an account"));
        assert!(answer
            .text
            .contains(&server.page_of("bob@example.org").await));
        let none = server
            .post(
                &mut admin,
                "/people",
                &[("name", "Eve"), ("email", "eve@example.org")],
            )
            .await;
        assert!(none.text.contains("Choose a role in at least one lab."));
        let taken = server
            .change(
                &mut admin,
                "bob@example.org",
                &[("email", "ada@example.org")],
            )
            .await;
        assert!(taken.text.contains("Another person has this email."));
    });
}

#[test]
fn a_lab_manager_reaches_no_further_than_their_labs() {
    with_server(HTTP, |server| async move {
        let mut admin = server.set_up().await;
        let mut manager = server
            .person("manager@example.org", "Lab A", "lab_manager")
            .await;
        let mut member = server.person("member@example.org", "Lab A", "member").await;
        server.person("other@example.org", "Lab B", "member").await;
        let (a, b) = (server.lab("Lab A").await, server.lab("Lab B").await);
        let (role_a, role_b) = (format!("role_{a}"), format!("role_{b}"));
        let roles = || async {
            let found: Vec<(String, String, String)> = sqlx::query_as(
                "SELECT p.email, l.name, lp.role FROM lab_person lp JOIN person p ON p.id = person_id \
                 JOIN lab l ON l.id = lab_id ORDER BY 1, 2",
            )
            .fetch_all(&server.pool)
            .await
            .unwrap();
            found
        };

        // What a form adds to the fields it was given counts for nothing.
        let form = [
            ("name", "Eve"),
            ("email", "eve@example.org"),
            ("administrator", "yes"),
            (role_b.as_str(), "member"),
        ];
        let before = roles().await;
        let none = server.post(&mut manager, "/people", &form).await;
        assert!(none.text.contains("Choose a role in at least one lab."));
        assert_eq!(roles().await, before);
        let answer = server
            .change(
                &mut manager,
                "member@example.org",
                &[("administrator", "yes"), (&role_b, "lab_manager")],
            )
            .await;
        assert_eq!(answer.status, StatusCode::SEE_OTHER);
        assert_eq!(roles().await, before);
        let administrators: i64 =
            sqlx::query_scalar("SELECT count(*) FROM person WHERE administrator")
                .fetch_one(&server.pool)
                .await
                .unwrap();
        assert_eq!(administrators, 1);

        // Nobody opens an account that reaches further than their own.
        let path = |email: &'static str| {
            let server = &server;
            async move { format!("{}/link", server.page_of(email).await) }
        };
        for email in ["ada@example.org", "other@example.org"] {
            let answer = server.post(&mut manager, &path(email).await, &[]).await;
            assert_eq!(answer.status, StatusCode::FORBIDDEN, "{email}");
        }
        let own = server
            .post(&mut manager, &path("member@example.org").await, &[])
            .await;
        assert_eq!(own.status, StatusCode::OK);

        // They can take a person of another lab into theirs, and that is all.
        let changes = [
            ("email", "mine@example.org"),
            (role_a.as_str(), "member"),
            ("active", "off"),
        ];
        let answer = server
            .change(&mut manager, "other@example.org", &changes)
            .await;
        assert_eq!(answer.status, StatusCode::SEE_OTHER, "{}", answer.text);
        let other = (
            "other@example.org".to_owned(),
            "Lab A".to_owned(),
            "member".to_owned(),
        );
        assert!(roles().await.contains(&other));
        let active: bool =
            sqlx::query_scalar("SELECT active FROM person WHERE email = 'other@example.org'")
                .fetch_one(&server.pool)
                .await
                .unwrap();
        assert!(active);
        let answer = server
            .post(&mut manager, &path("other@example.org").await, &[])
            .await;
        assert_eq!(answer.status, StatusCode::FORBIDDEN);

        // A member changes nobody, and a manager no lab.
        let person = server.page_of("manager@example.org").await;
        for path in ["/people/new", &person, "/labs/new"] {
            assert_eq!(
                server.get(&mut member, path).await.status,
                StatusCode::FORBIDDEN,
                "{path}"
            );
        }
        for path in ["/people", &person, &format!("{person}/link"), "/labs"] {
            let form = [
                ("name", "x"),
                ("email", "x@example.org"),
                ("country", ""),
                ("time_zone", ""),
            ];
            assert_eq!(
                server.post(&mut member, path, &form).await.status,
                StatusCode::FORBIDDEN,
                "{path}"
            );
        }
        let lab = [
            ("name", "Mine"),
            ("country", ""),
            ("time_zone", ""),
            ("why", "x"),
        ];
        for path in ["/labs", &format!("/labs/{a}")] {
            assert_eq!(
                server.post(&mut manager, path, &lab).await.status,
                StatusCode::FORBIDDEN
            );
        }
        let setup = server.get(&mut member, "/setup").await.text;
        assert!(setup.contains("manager@example.org") && setup.contains(">Ada"));
        assert!(!setup.contains("Add a person") && !setup.contains("href=\"/people"));
        server.signed_in(&mut admin).await;
    });
}

#[test]
fn an_open_link_does_not_grow_with_its_account() {
    with_server(HTTP, |server| async move {
        let mut admin = server.set_up().await;
        let mut manager = server
            .person("manager@example.org", "Lab A", "lab_manager")
            .await;
        let role_b = format!("role_{}", server.lab("Lab B").await);

        // The manager has seen this link. It must not open what the
        // administrator adds to the account.
        let seen = server
            .invite(&mut manager, "bob", &[("Lab A", "member")])
            .await;
        let answer = server
            .change(&mut admin, "bob@example.org", &[(&role_b, "lab_manager")])
            .await;
        assert_eq!(answer.status, StatusCode::SEE_OTHER);
        assert!(!server.works(&seen).await);

        // Nor do links outlast the manager who made them.
        let seen = server
            .invite(&mut manager, "carol", &[("Lab A", "member")])
            .await;
        server
            .change(&mut admin, "manager@example.org", &[("active", "off")])
            .await;
        assert!(!server.works(&seen).await);
        assert!(!server.signed_in(&mut manager).await);

        // Switching a person off closes their link too.
        let open = server
            .invite(&mut admin, "dan", &[("Lab A", "member")])
            .await;
        server
            .change(&mut admin, "dan@example.org", &[("active", "off")])
            .await;
        assert!(!server.works(&open).await);
        let page = server
            .get(&mut admin, &server.page_of("dan@example.org").await)
            .await
            .text;
        assert!(
            page.contains("Can sign in changed from yes to no") && page.contains("Reason: A test")
        );
    });
}

#[test]
fn an_administrator_always_remains() {
    with_server(HTTP, |server| async move {
        let mut ada = server.set_up().await;
        for change in ["administrator", "active"] {
            let answer = server
                .change(&mut ada, "ada@example.org", &[(change, "off")])
                .await;
            assert_eq!(answer.status, StatusCode::SEE_OTHER);
        }
        assert!(server
            .get(&mut ada, "/setup")
            .await
            .text
            .contains("Add a lab"));

        // Two who take the role from each other at once cannot both succeed.
        let mut bob = server.person("bob@example.org", "Lab A", "member").await;
        server
            .change(&mut ada, "bob@example.org", &[("administrator", "yes")])
            .await;
        tokio::join!(
            server.change(&mut ada, "bob@example.org", &[("administrator", "off")]),
            server.change(
                &mut bob,
                "ada@example.org",
                &[("administrator", "off"), ("active", "off")]
            ),
        );
        let left: i64 =
            sqlx::query_scalar("SELECT count(*) FROM person WHERE administrator AND active")
                .fetch_one(&server.pool)
                .await
                .unwrap();
        assert_eq!(left, 1);
    });
}

#[test]
fn labs_are_added_and_changed() {
    with_server(HTTP, |server| async move {
        let mut admin = server.set_up().await;
        let form =
            |name: &'static str, zone: &'static str, version: &'static str, why: &'static str| {
                [
                    ("name", name),
                    ("country", "Kenya"),
                    ("time_zone", zone),
                    ("version", version),
                    ("why", why),
                ]
            };
        let wrong = server
            .post(&mut admin, "/labs", &form("Lab C", "Nairobi", "0", ""))
            .await;
        assert!(wrong.text.contains("Choose a time zone from the list"));
        let taken = server
            .post(&mut admin, "/labs", &form("LAB A", "", "0", ""))
            .await;
        assert!(taken.text.contains("Another lab has this name."));
        let added = server
            .post(
                &mut admin,
                "/labs",
                &form("Lab C", "Africa/Nairobi", "0", ""),
            )
            .await;
        assert_eq!(added.to, "/setup");
        let path = format!("/labs/{}", server.lab("Lab C").await);
        let no_reason = server
            .post(&mut admin, &path, &form("Air lab", "", "1", ""))
            .await;
        assert!(no_reason.text.contains("Say why"));
        server
            .post(
                &mut admin,
                &path,
                &form("Air lab", "", "1", "Its real name"),
            )
            .await;
        let late = server
            .post(&mut admin, &path, &form("Lab D", "", "1", "Late"))
            .await;
        assert!(late.text.contains("Somebody else changed this lab"));
        let page = server.get(&mut admin, &path).await.text;
        for text in [
            "Name changed from Lab C to Air lab",
            "Time zone changed from Africa/Nairobi to nothing",
            "Reason: Its real name",
        ] {
            assert!(page.contains(text), "the history has no: {text}");
        }
        assert!(server
            .get(&mut admin, "/devices/new")
            .await
            .text
            .contains("Air lab"));
    });
}

#[test]
fn a_browser_asks_whether_its_copy_of_the_styles_is_current() {
    with_server(HTTP, |server| async move {
        let ask = |mark: Option<String>| {
            let mut request = Request::get("/static/app.css");
            if let Some(mark) = mark {
                request = request.header(header::IF_NONE_MATCH, mark);
            }
            server
                .router
                .clone()
                .oneshot(request.body(Body::empty()).unwrap())
        };
        let first = ask(None).await.unwrap();
        assert_eq!(first.headers()[header::CACHE_CONTROL], "no-cache");
        let mark = first.headers()[header::ETAG].to_str().unwrap().to_owned();
        assert_eq!(
            ask(Some(mark)).await.unwrap().status(),
            StatusCode::NOT_MODIFIED
        );
        let older = ask(Some("\"older\"".to_owned())).await.unwrap();
        assert_eq!(older.status(), StatusCode::OK);
    });
}

/// A file as a browser sends it.
type Upload<'a> = Option<(&'a str, &'a [u8])>;

const PDF: &[u8] = b"%PDF-1.4 a made-up certificate";

fn ago(days: i64) -> String {
    (chrono::Utc::now().date_naive() - chrono::Duration::days(days)).to_string()
}

impl Server {
    async fn send_file(
        &self,
        by: &mut Browser,
        path: &str,
        form: &[(&str, &str)],
        file: Upload<'_>,
    ) -> Answer {
        let mut body = Vec::new();
        for (name, value) in form {
            let part = format!(
                "--edge\r\ncontent-disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
            );
            body.extend(part.as_bytes());
        }
        let (name, bytes) = file.unwrap_or(("", b""));
        let part = format!(
            "--edge\r\ncontent-disposition: form-data; name=\"certificate\"; filename=\"{name}\"\r\n\
             content-type: application/octet-stream\r\n\r\n"
        );
        body.extend(part.as_bytes());
        body.extend(bytes);
        body.extend(b"\r\n--edge--\r\n");
        let request = Request::post(path)
            .header(header::CONTENT_TYPE, "multipart/form-data; boundary=edge")
            .header("sec-fetch-site", "same-origin")
            .body(Body::from(body))
            .unwrap();
        self.send(by, request).await
    }

    /// Adds a calibration and returns its page's path.
    async fn calibrate(&self, by: &mut Browser, form: &[(&str, &str)], file: Upload<'_>) -> String {
        let answer = self.send_file(by, "/calibrations", form, file).await;
        assert_eq!(answer.status, StatusCode::SEE_OTHER, "{}", answer.text);
        let id = answer.to.strip_prefix("/calibrations?added=").unwrap();
        assert_eq!(self.get(by, &answer.to).await.status, StatusCode::OK);
        format!("/calibrations/{id}")
    }
}

fn calibration<'a>(
    device: &'a str,
    corrects: &'a str,
    factor: &'a str,
    from: &'a str,
) -> Vec<(&'a str, &'a str)> {
    vec![
        ("device", device),
        ("corrects", corrects),
        ("factor", factor),
        ("offset", "0"),
        ("valid_from", from),
        ("lasts", "12"),
        ("unit", "months"),
        ("method", "Compared with a reference"),
        ("done_by", "Ada"),
    ]
}

/// The form with some of its fields changed or added.
fn with<'a>(
    form: &[(&'a str, &'a str)],
    changes: &[(&'a str, &'a str)],
) -> Vec<(&'a str, &'a str)> {
    let mut form: Vec<_> = form
        .iter()
        .filter(|(name, _)| changes.iter().all(|(other, _)| other != name))
        .copied()
        .collect();
    form.extend(changes);
    form
}

#[test]
fn a_calibration_is_added_with_its_certificate() {
    with_server(HTTP, |server| async move {
        let mut admin = server.set_up().await;
        let code = server
            .register(&mut admin, "Lab A", "Logger 014", "1")
            .await;
        assert!(server
            .get(&mut admin, "/devices")
            .await
            .text
            .contains("None yet"));
        assert!(server
            .get(&mut admin, "/calibrations")
            .await
            .text
            .contains("Never calibrated"));

        // A comma for the decimals, as people in half of Europe type it, and
        // the zero at the end, which says how well the factor is known.
        let from = ago(10);
        let form = with(
            &calibration(&code, "pm2_5", "0,90", &from),
            &[("offset", "-2")],
        );
        let path = server
            .calibrate(&mut admin, &form, Some(("Zertifikat \"ä\"; x.pdf", PDF)))
            .await;
        let page = server.get(&mut admin, &path).await.text;
        for text in [
            "× 0.90 − 2",
            "12 months",
            "Compared with a reference",
            "Ada",
        ] {
            assert!(page.contains(text), "the page has no {text}");
        }
        let list = server.get(&mut admin, "/calibrations").await.text;
        assert!(list.contains("× 0.90 − 2") && !list.contains("Never calibrated"));
        assert!(server
            .get(&mut admin, "/devices")
            .await
            .text
            .contains("PM2.5 in force"));
        let device = server
            .get(&mut admin, &format!("/devices/{code}"))
            .await
            .text;
        assert!(device.contains("Calibrated: PM2.5 × 0.90 − 2, valid from"));

        // The file comes back as it was, to be saved and not opened in place.
        let file = page
            .split("/certificates/")
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap();
        let mut request = Request::get(format!("/certificates/{file}"));
        request = request.header(header::COOKIE, admin.0.clone().unwrap());
        let response = server
            .router
            .clone()
            .oneshot(request.body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.headers()[header::CONTENT_TYPE], "application/pdf");
        let named = response.headers()[header::CONTENT_DISPOSITION]
            .to_str()
            .unwrap()
            .to_owned();
        assert!(
            named.starts_with("attachment; filename*=UTF-8''Zertifikat"),
            "{named}"
        );
        assert_eq!(
            response.into_body().collect().await.unwrap().to_bytes(),
            PDF
        );
        let stranger = server
            .get(&mut Browser::default(), &format!("/certificates/{file}"))
            .await;
        assert_eq!(stranger.to, "/sign-in");
    });
}

#[test]
fn a_form_that_cannot_be_right_is_sent_back() {
    with_server(HTTP, |server| async move {
        let mut admin = server.set_up().await;
        let code = server
            .register(&mut admin, "Lab A", "Logger 014", "1")
            .await;
        let today = ago(0);
        let good = calibration(&code, "co", "0.98", &today);
        let far = ago(-30);
        for (change, message) in [
            (("device", ""), "Choose a device."),
            (("corrects", ""), "Choose what it corrects."),
            (("factor", "abc"), "Enter a number, such as 0.98."),
            (("factor", "0"), "Enter a number above 0"),
            (("valid_from", &far), "This day is in the future."),
            (("valid_from", "soon"), "Enter a day."),
            (("lasts", "1.5"), "Enter a whole number"),
            (("lasts", "0"), "Enter at most 10 years"),
        ] {
            let answer = server
                .send_file(&mut admin, "/calibrations", &with(&good, &[change]), None)
                .await;
            assert_eq!(
                answer.status,
                StatusCode::UNPROCESSABLE_ENTITY,
                "{change:?}"
            );
            assert!(
                answer.text.contains(message),
                "{change:?} says no {message}"
            );
        }
        // What is no certificate, whatever it is called, and one that is too big.
        let page = server
            .send_file(
                &mut admin,
                "/calibrations",
                &good,
                Some(("a.pdf", b"<script>")),
            )
            .await;
        assert!(page.text.contains("Use a PDF, or a JPEG or PNG picture."));
        let big = [PDF, &vec![0; 10 * 1024 * 1024]].concat();
        let page = server
            .send_file(&mut admin, "/calibrations", &good, Some(("a.pdf", &big)))
            .await;
        assert!(page.text.contains("Use a file of at most 10 MB."));
        let huge = vec![0; 13 * 1024 * 1024];
        let page = server
            .send_file(&mut admin, "/calibrations", &good, Some(("a.pdf", &huge)))
            .await;
        assert!(page.text.contains("The certificate is too large."));
        // A page that is shown again has lost the file, and says so.
        let bad = with(&good, &[("factor", "")]);
        let page = server
            .send_file(&mut admin, "/calibrations", &bad, Some(("a.pdf", PDF)))
            .await;
        assert!(page.text.contains("Choose the certificate again."));
        let none: i64 = sqlx::query_scalar("SELECT count(*) FROM calibration")
            .fetch_one(&server.pool)
            .await
            .unwrap();
        assert_eq!(none, 0);

        let words = |form: &str| {
            let server = &server;
            let mut admin = admin.clone();
            let path = format!("/calibrations/effect?{form}");
            async move { server.get(&mut admin, &path).await.text }
        };
        assert_eq!(
            words("factor=0,98&offset=1&valid_from=2026-04-09&lasts=12&unit=months").await,
            "Ends 9 April 2027. You get a warning from 10 March 2027. A reading of 100 becomes 99."
        );
        assert_eq!(
            words("factor=&offset=&valid_from=2026-04-09&lasts=&unit=days").await,
            "Stays in force until the next one. No warning."
        );
    });
}

#[test]
fn a_new_calibration_stands_beside_the_old_one() {
    with_server(HTTP, |server| async move {
        let mut admin = server.set_up().await;
        let code = server
            .register(&mut admin, "Lab A", "Logger 014", "1")
            .await;
        let (old, new, long_ago) = (ago(40), ago(5), ago(400));
        let first = server
            .calibrate(&mut admin, &calibration(&code, "pm2_5", "0.82", &old), None)
            .await;
        server
            .calibrate(&mut admin, &calibration(&code, "pm2_5", "0.90", &new), None)
            .await;
        let replaced = server.get(&mut admin, &first).await.text;
        assert!(replaced.contains("Replaced") && !replaced.contains("End it early"));
        let list = server.get(&mut admin, "/calibrations").await.text;
        assert!(list.contains("× 0.90") && !list.contains("× 0.82"));
        let device = server
            .get(&mut admin, &format!("/devices/{code}"))
            .await
            .text;
        assert!(device.contains("Earlier ones (1)"));

        // Two from one day would leave it open which one counts.
        let again = server
            .send_file(
                &mut admin,
                "/calibrations",
                &calibration(&code, "pm2_5", "0.91", &new),
                None,
            )
            .await;
        assert!(again
            .text
            .contains("This device already has a calibration of PM2.5 from this day."));
        server
            .calibrate(&mut admin, &calibration(&code, "co", "1.04", &new), None)
            .await;

        // One that ran out asks for attention, and so does one that soon will.
        let other = server.register(&mut admin, "Lab A", "Lascar 23", "2").await;
        server
            .calibrate(
                &mut admin,
                &calibration(&other, "co", "0.97", &long_ago),
                None,
            )
            .await;
        let third = server.register(&mut admin, "Lab A", "Lascar 24", "3").await;
        let soon = with(
            &calibration(&third, "co", "0.99", &new),
            &[("lasts", "6"), ("unit", "days")],
        );
        server.calibrate(&mut admin, &soon, None).await;
        let devices = server.get(&mut admin, "/devices").await.text;
        for text in ["CO ended", "CO ends soon", "in force"] {
            assert!(devices.contains(text), "the list has no {text}");
        }
        let list = server.get(&mut admin, "/calibrations").await.text;
        assert!(list.contains(", in 1 day<"));
        assert!(list.find("Ended ").unwrap() < list.find(", in 1 day").unwrap());
    });
}

#[test]
fn a_calibration_ends_early_and_mistakes_are_corrected() {
    with_server(HTTP, |server| async move {
        let mut admin = server.set_up().await;
        let code = server
            .register(&mut admin, "Lab A", "Logger 041", "1")
            .await;
        let (from, swapped, before, next) = (ago(30), ago(3), ago(31), ago(1));
        let form = calibration(&code, "co", "1.02", &from);
        let path = server.calibrate(&mut admin, &form, None).await;
        let end = format!("{path}/end");

        let early = server
            .post(
                &mut admin,
                &end,
                &[("on", &before), ("why", "x"), ("version", "1")],
            )
            .await;
        assert!(early
            .text
            .contains("This day is before the calibration starts."));
        let silent = server
            .post(
                &mut admin,
                &end,
                &[("on", &swapped), ("why", ""), ("version", "1")],
            )
            .await;
        assert!(silent.text.contains("Say why"));
        let done = server
            .post(
                &mut admin,
                &end,
                &[
                    ("on", &swapped),
                    ("why", "Sensor swapped"),
                    ("version", "1"),
                ],
            )
            .await;
        assert_eq!(done.to, path);
        let list = server.get(&mut admin, "/calibrations").await.text;
        assert!(list.contains(": Sensor swapped"), "{list}");

        // Somebody who had the page open from before overwrites nothing.
        let late = with(
            &form,
            &[("version", "1"), ("counts", "yes"), ("why", "Late")],
        );
        let answer = server.send_file(&mut admin, &path, &late, None).await;
        assert!(answer
            .text
            .contains("Somebody else changed this calibration"));

        // A typing mistake is corrected, with the certificate that came late.
        let fix = with(
            &form,
            &[
                ("version", "2"),
                ("counts", "yes"),
                ("why", "Typing mistake"),
                ("factor", "1.20"),
                ("ended_early", &swapped),
            ],
        );
        let answer = server
            .send_file(&mut admin, &path, &fix, Some(("late.pdf", PDF)))
            .await;
        assert_eq!(answer.to, path, "{}", answer.text);
        let page = server.get(&mut admin, &path).await.text;
        for text in [
            "Correction changed from × 1.02 to × 1.20",
            "Certificates changed from nothing to late.pdf",
            "Reason: Typing mistake",
            ": Sensor swapped",
        ] {
            assert!(page.contains(text), "the page has no: {text}");
        }
        let device = server
            .get(&mut admin, &format!("/devices/{code}"))
            .await
            .text;
        assert!(device.contains("Calibration of CO: Correction changed from"));

        // One that should not be there stops counting, and makes room for the
        // right one of the same day.
        let wrong = server
            .calibrate(&mut admin, &calibration(&code, "co", "9", &next), None)
            .await;
        let off = with(
            &calibration(&code, "co", "9", &next),
            &[("version", "1"), ("why", "Wrong device")],
        );
        assert_eq!(
            server.send_file(&mut admin, &wrong, &off, None).await.to,
            wrong
        );
        assert!(server
            .get(&mut admin, &wrong)
            .await
            .text
            .contains("Entered by mistake"));
        server
            .calibrate(&mut admin, &calibration(&code, "co", "1.1", &next), None)
            .await;
        for statement in [
            "DELETE FROM calibration",
            "DELETE FROM certificate",
            "UPDATE certificate SET name = 'x'",
        ] {
            assert!(server.pool.execute(statement).await.is_err(), "{statement}");
        }
    });
}

#[test]
fn only_managers_of_its_lab_calibrate_a_device() {
    with_server(HTTP, |server| async move {
        let mut admin = server.set_up().await;
        let mut manager = server
            .person("manager@example.org", "Lab A", "lab_manager")
            .await;
        let mut member = server.person("member@example.org", "Lab A", "member").await;
        let ours = server
            .register(&mut admin, "Lab A", "Logger 014", "1")
            .await;
        let theirs = server.register(&mut admin, "Lab B", "UPAS 07", "2").await;
        let day = ago(1);
        let path = server
            .calibrate(
                &mut admin,
                &calibration(&theirs, "pm2_5", "1.01", &day),
                None,
            )
            .await;
        server
            .calibrate(
                &mut manager,
                &calibration(&ours, "pm2_5", "0.9", &day),
                None,
            )
            .await;

        let change = with(
            &calibration(&theirs, "pm2_5", "2", &day),
            &[("version", "1"), ("counts", "yes"), ("why", "x")],
        );
        for browser in [&mut manager, &mut member] {
            let list = server.get(browser, "/calibrations").await.text;
            assert!(list.contains("× 1.01") && list.contains("× 0.9"));
            let page = server.get(browser, &path).await.text;
            assert!(!page.contains("End it early") && !page.contains("Correct a mistake"));
            let form = calibration(&theirs, "co", "1", &day);
            for (path, form) in [("/calibrations", &form), (&path, &change)] {
                let answer = server.send_file(browser, path, form, None).await;
                assert_eq!(answer.status, StatusCode::FORBIDDEN, "{path}");
            }
            let end = [("on", day.as_str()), ("why", "x"), ("version", "1")];
            let answer = server.post(browser, &format!("{path}/end"), &end).await;
            assert_eq!(answer.status, StatusCode::FORBIDDEN);
        }
        let form = calibration(&ours, "co", "1", &day);
        let answer = server
            .send_file(&mut member, "/calibrations", &form, None)
            .await;
        assert_eq!(answer.status, StatusCode::FORBIDDEN);
        assert!(!server
            .get(&mut member, "/calibrations")
            .await
            .text
            .contains("Add a calibration"));
        let list = server
            .get(&mut manager, &format!("/calibrations?device={theirs}"))
            .await
            .text;
        assert!(!list.contains(&format!("value=\"{theirs}\"")));
    });
}
