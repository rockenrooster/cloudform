//! Optional alert emails over SMTP. Phones get every alert anyway; email reaches you when no phone
//! is checking in. The password is stored encrypted for this PC (DPAPI) and never sent back out.

use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::{post, put};
use axum::{Json, Router};
use cf_proto::{EmailSettings, Level, SmtpSecurity};
use lettre::message::Mailbox;
use lettre::message::header::ContentType;
use lettre::transport::smtp::authentication::Credentials;
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};
use serde::Deserialize;

use crate::app::{App, kv_get, kv_set};
use crate::auth::Admin;
use crate::error::{ApiResult, AppError};

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/admin/email/password", put(set_password))
        .route("/admin/email/test", post(test))
}

/// What a send needs, gathered up front so the send itself can run in the background.
pub struct Outbox {
    s: EmailSettings,
    password: Option<String>,
    server_name: String,
    link: Option<String>,
}

pub async fn password_set(app: &App) -> bool {
    password(app).await.is_some()
}

async fn password(app: &App) -> Option<String> {
    let hexs = app
        .state
        .read(|c| kv_get(c, "smtp_password"))
        .await
        .ok()
        .flatten()?;
    let bytes = crate::fsutil::unprotect(&hex::decode(hexs).ok()?).ok()?;
    String::from_utf8(bytes).ok()
}

pub async fn outbox(app: &App) -> Outbox {
    let s = app.settings();
    Outbox {
        password: password(app).await,
        server_name: s.server_name.clone(),
        link: crate::tls::public_url(&s).map(|u| format!("{u}/settings/health")),
        s: s.email,
    }
}

pub async fn send(o: &Outbox, subject: &str, body: &str) -> Result<()> {
    let s = &o.s;
    if s.smtp_host.trim().is_empty() || s.to.trim().is_empty() {
        bail!("Set the mail server and at least one recipient first.");
    }
    let host = s.smtp_host.trim();
    let builder = match s.security {
        SmtpSecurity::Tls => AsyncSmtpTransport::<Tokio1Executor>::relay(host)?,
        SmtpSecurity::Starttls => AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(host)?,
        SmtpSecurity::None => AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(host),
    };
    let mut builder = builder
        .port(s.smtp_port)
        .timeout(Some(Duration::from_secs(30)));
    if !s.username.trim().is_empty() {
        builder = builder.credentials(Credentials::new(
            s.username.trim().to_string(),
            o.password.clone().unwrap_or_default(),
        ));
    }
    let from = if s.from.trim().is_empty() {
        s.username.trim()
    } else {
        s.from.trim()
    };
    let from: Mailbox = format!("{} <{from}>", o.server_name)
        .parse()
        .or_else(|_| from.parse())
        .context("sender address")?;
    let mut m = Message::builder()
        .from(from)
        .subject(format!("[{}] {subject}", o.server_name));
    for to in
        s.to.split([',', ';'])
            .map(str::trim)
            .filter(|t| !t.is_empty())
    {
        m = m.to(to.parse().with_context(|| format!("recipient {to}"))?);
    }
    let mut text = body.to_string();
    if let Some(l) = &o.link {
        text.push_str(&format!("\n\nOpen the health page: {l}\n"));
    }
    let msg = m.header(ContentType::TEXT_PLAIN).body(text)?;
    builder.build().send(msg).await?;
    Ok(())
}

/// Emails a new alert in the background when email alerts are on.
pub async fn alert(app: &App, level: Level, title: &str, detail: &str) {
    let o = outbox(app).await;
    if !o.s.enabled {
        return;
    }
    let tag = match level {
        Level::Error => "Problem: ",
        Level::Warn => "",
        Level::Ok => return,
    };
    let (subject, body) = (format!("{tag}{title}"), detail.to_string());
    tokio::spawn(async move {
        if let Err(e) = send(&o, &subject, &body).await {
            tracing::warn!("alert email: {e:#}");
        }
    });
}

#[derive(Deserialize)]
struct PasswordBody {
    password: String,
}

async fn set_password(
    State(app): State<Arc<App>>,
    Admin(c): Admin,
    Json(b): Json<PasswordBody>,
) -> ApiResult<StatusCode> {
    let stored = if b.password.is_empty() {
        None
    } else {
        Some(hex::encode(crate::fsutil::protect(b.password.as_bytes())?))
    };
    let set = stored.is_some();
    app.state
        .write(move |db| {
            match stored {
                Some(s) => kv_set(db, "smtp_password", &s)?,
                None => {
                    db.execute("DELETE FROM kv WHERE key = 'smtp_password'", [])?;
                }
            }
            Ok(())
        })
        .await?;
    app.audit(
        Some(c.user.id),
        c.client.ip,
        "email_password",
        if set { "set" } else { "cleared" },
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

/// Sends a test email with the saved settings and reports what went wrong, if anything.
async fn test(State(app): State<Arc<App>>, Admin(_c): Admin) -> ApiResult<StatusCode> {
    let o = outbox(&app).await;
    send(
        &o,
        "Test email",
        "Email alerts work. You'll get one when a drive goes missing, the disk fills up, a phone stops backing up, or something else needs a look.",
    )
    .await
    .map_err(|e| AppError::bad(format!("Couldn't send: {e:#}")))?;
    Ok(StatusCode::NO_CONTENT)
}
