//! The pages. Every page but sign-in and first setup needs an account, which
//! the routes below see to in one place.
mod devices;
mod label;
mod signin;

use crate::{
    account::{Accounts, Person},
    config::Config,
    store::Store,
};
use askama::Template;
use axum::{
    extract::{Request, State},
    http::{header, HeaderValue, Method, StatusCode},
    middleware::{self, Next},
    response::{Html, IntoResponse, Redirect, Response},
    routing::{get, post},
    Router,
};
use axum_login::AuthManagerLayerBuilder;
use std::sync::Arc;
use tower_sessions::{cookie::SameSite, Expiry, SessionManagerLayer};
use tower_sessions_sqlx_store::PostgresStore;

pub type AuthSession = axum_login::AuthSession<Accounts>;

/// What the pages share.
#[derive(Clone)]
pub struct App {
    pub store: Store,
    /// The code that first setup asks for, while the server has no person.
    pub setup_code: Option<Arc<str>>,
}

/// How long a person stays signed in without opening a page.
const SIGNED_IN: time::Duration = time::Duration::days(14);

pub fn router(config: &Config, app: App, sessions: PostgresStore) -> Router {
    let sessions = SessionManagerLayer::new(sessions)
        .with_name("workbench_session")
        .with_secure(config.secure())
        .with_http_only(true)
        // Lax, so that a link in an email opens signed in. A form sent from
        // another site is refused by `same_site_only`.
        .with_same_site(SameSite::Lax)
        .with_expiry(Expiry::OnInactivity(SIGNED_IN));
    let accounts = AuthManagerLayerBuilder::new(Accounts::new(app.store.clone()), sessions).build();

    let signed_in = Router::new()
        .route("/", get(|| async { Redirect::to("/devices") }))
        .route("/devices", get(devices::list).post(devices::register))
        .route("/devices/new", get(devices::new))
        .route("/devices/{code}", get(devices::show).post(devices::edit))
        .route("/devices/{code}/edit", get(devices::edit_form))
        .route("/devices/{code}/label", get(label::page))
        .route("/sign-out", post(signin::sign_out))
        .fallback(|| async { AppError::NotFound })
        .route_layer(middleware::from_fn(require_account));

    Router::new()
        .merge(signed_in)
        .route("/sign-in", get(signin::form).post(signin::sign_in))
        .route("/setup", get(signin::setup_form).post(signin::set_up))
        .layer(accounts)
        // The routes below need no session, so they make none.
        .route("/health", get(health))
        .route("/static/{*path}", get(asset))
        .layer(middleware::from_fn(same_site_only))
        .layer(middleware::from_fn(headers))
        .with_state(app)
}

/// Sends a person who is not signed in to the sign-in page, and hands the
/// person who is to the page.
async fn require_account(session: AuthSession, mut request: Request, next: Next) -> Response {
    match session.user().await {
        Some(person) => {
            request.extensions_mut().insert(person);
            next.run(request).await
        }
        None => Redirect::to("/sign-in").into_response(),
    }
}

/// Refuses a form that another site sends in a signed-in person's name.
async fn same_site_only(request: Request, next: Next) -> Response {
    if matches!(*request.method(), Method::GET | Method::HEAD) || is_same_site(&request) {
        next.run(request).await
    } else {
        AppError::Refused("This form did not come from one of the server's own pages.")
            .into_response()
    }
}

fn is_same_site(request: &Request) -> bool {
    let header = |name: header::HeaderName| request.headers().get(name)?.to_str().ok();
    if let Some(site) = header(header::HeaderName::from_static("sec-fetch-site")) {
        return site == "same-origin";
    }
    // An older browser, or a plain http address, sends only where it came from.
    match (header(header::ORIGIN), header(header::HOST)) {
        (Some(origin), Some(host)) => origin
            .split_once("://")
            .is_some_and(|(_, from)| from == host),
        _ => false,
    }
}

/// Tells the browser to take nothing from other sites, and to keep no copy of
/// a page.
async fn headers(request: Request, next: Next) -> Response {
    const ONLY_OURS: &str = "default-src 'none'; style-src 'self'; script-src 'self'; \
         font-src 'self'; img-src 'self'; connect-src 'self'; form-action 'self'; \
         base-uri 'none'; frame-ancestors 'none'";
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    for (name, value) in [
        (header::CONTENT_SECURITY_POLICY, ONLY_OURS),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::REFERRER_POLICY, "same-origin"),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    headers
        .entry(header::CACHE_CONTROL)
        .or_insert(HeaderValue::from_static("no-store"));
    response
}

async fn health(State(app): State<App>) -> Result<&'static str, AppError> {
    sqlx::query("SELECT 1").execute(&app.store.pool).await?;
    Ok("ok")
}

/// The styles, scripts and fonts, which are part of the program itself.
async fn asset(axum::extract::Path(path): axum::extract::Path<String>) -> Response {
    macro_rules! files {
        ($($name:literal: $kind:literal),* $(,)?) => {
            match path.as_str() {
                $($name => ($kind, &include_bytes!(concat!("../static/", $name))[..]),)*
                _ => return StatusCode::NOT_FOUND.into_response(),
            }
        };
    }
    let (kind, bytes) = files! {
        "app.css": "text/css; charset=utf-8",
        "app.js": "text/javascript; charset=utf-8",
        "fonts/sans-latin-400.woff2": "font/woff2",
        "fonts/sans-latin-500.woff2": "font/woff2",
        "fonts/sans-latin-600.woff2": "font/woff2",
        "fonts/sans-latin-ext-400.woff2": "font/woff2",
        "fonts/sans-latin-ext-500.woff2": "font/woff2",
        "fonts/sans-latin-ext-600.woff2": "font/woff2",
        "fonts/mono-latin-500.woff2": "font/woff2",
        "fonts/mono-latin-ext-500.woff2": "font/woff2",
    };
    // An hour: a new version of the server must not leave old styles behind
    // for long.
    let keep = if kind == "font/woff2" {
        "max-age=604800"
    } else {
        "max-age=3600"
    };
    (
        [(header::CONTENT_TYPE, kind), (header::CACHE_CONTROL, keep)],
        bytes,
    )
        .into_response()
}

/// Why a page could not be shown.
#[derive(Debug)]
pub enum AppError {
    NotFound,
    /// The person may not do this, and why.
    Refused(&'static str),
    Failed(anyhow::Error),
}

impl<E: Into<anyhow::Error>> From<E> for AppError {
    fn from(error: E) -> Self {
        Self::Failed(error.into())
    }
}

#[derive(Template)]
#[template(path = "problem.html")]
struct ProblemPage<'a> {
    title: &'a str,
    message: &'a str,
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let (status, title, message) = match &self {
            Self::NotFound => (
                StatusCode::NOT_FOUND,
                "Nothing here",
                "No page or device has this address.",
            ),
            Self::Refused(why) => (StatusCode::FORBIDDEN, "Not allowed", *why),
            Self::Failed(error) => {
                // The cause goes to the log, which only the server's keeper sees.
                tracing::error!("a page failed: {error:#}");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Something went wrong",
                    "The server could not do this. Try again. If it happens again, tell the person who looks after the server.",
                )
            }
        };
        match (ProblemPage { title, message }).render() {
            Ok(html) => (status, Html(html)).into_response(),
            Err(_) => (status, message.to_owned()).into_response(),
        }
    }
}

type Page = Result<Response, AppError>;

fn page(template: &impl Template) -> Page {
    Ok(Html(template.render()?).into_response())
}

/// A page to show again because of what was typed.
fn page_again(template: &impl Template) -> Page {
    Ok((StatusCode::UNPROCESSABLE_ENTITY, Html(template.render()?)).into_response())
}

/// What the foot of the menu says a person is.
fn standing(person: &Person) -> String {
    if person.administrator {
        return "Administrator".into();
    }
    let labs: Vec<String> = person
        .labs
        .iter()
        .map(|lab| format!("{}, {}", lab.role.label(), lab.lab))
        .collect();
    labs.join("; ")
}
