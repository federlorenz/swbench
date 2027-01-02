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
        let answer = self.post(&mut browser, "/setup", &form).await;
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
        assert_eq!(server.get(&mut browser, "/sign-in").await.to, "/setup");

        let password = random_password().unwrap();
        let wrong = server
            .post(&mut browser, "/setup", &setup_form("a guess", &password))
            .await;
        assert_eq!(wrong.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(wrong.text.contains("This is not the code"));
        assert!(
            !wrong.text.contains(&password),
            "the page shows the password"
        );
        let short = server
            .post(&mut browser, "/setup", &setup_form(CODE, "short"))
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
        assert_eq!(server.get(&mut browser, "/setup").await.to, "/sign-in");
        server
            .post(&mut browser, "/setup", &setup_form(CODE, &password))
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
        let paths = ["/", "/devices", "/devices/new"]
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
