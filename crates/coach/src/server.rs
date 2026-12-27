//! Serves the chess tools over HTTP on this machine only.

use std::{
    collections::HashMap,
    fmt, io,
    net::{Ipv4Addr, SocketAddr},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use axum::{
    Router,
    extract::{Request, State},
    http::{StatusCode, header::AUTHORIZATION},
    middleware::{Next, from_fn_with_state},
    response::Response,
};
use rmcp::transport::streamable_http_server::{
    StreamableHttpServerConfig, StreamableHttpService, session::never::NeverSessionManager,
};
use tokio::{net::TcpListener, sync::oneshot, task::JoinHandle};

use crate::{question::Question, tools::ChessTools};

const PATH: &str = "/mcp";

/// An MCP server on `127.0.0.1` with a random port. Stops when dropped.
#[derive(Debug)]
pub struct ToolServer {
    address: SocketAddr,
    open: OpenQuestions,
    stop: Option<oneshot::Sender<()>>,
    task: JoinHandle<()>,
}

impl ToolServer {
    pub async fn start() -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let address = listener.local_addr()?;
        let open = OpenQuestions::default();

        // Each request stands alone, so there are no sessions that could
        // outlive a question. No web page has any business here, so requests
        // that name an origin are refused.
        let config = StreamableHttpServerConfig::default()
            .with_legacy_session_mode(false)
            .with_json_response(true)
            .with_allowed_hosts([address.to_string()])
            .enforce_origin_validation();
        let service = StreamableHttpService::new(
            || Ok(ChessTools),
            Arc::new(NeverSessionManager::default()),
            config,
        );
        let app = Router::new()
            .route_service(PATH, service)
            .layer(from_fn_with_state(open.clone(), attach_question));

        let (stop, stopped) = oneshot::channel::<()>();
        let task = tokio::spawn(async move {
            // Serving ends when `stop` is used or dropped.
            tokio::select! {
                _ = axum::serve(listener, app) => {}
                _ = stopped => {}
            }
        });
        Ok(Self {
            address,
            open,
            stop: Some(stop),
            task,
        })
    }

    pub fn url(&self) -> String {
        format!("http://{}{PATH}", self.address)
    }

    /// Lets whoever holds the ticket's token use the tools for this question,
    /// until the ticket is dropped.
    pub fn open(&self, question: Question) -> io::Result<Ticket> {
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes).map_err(io::Error::other)?;
        let token: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        self.open.lock().insert(token.clone(), Arc::new(question));
        Ok(Ticket {
            token,
            open: self.open.clone(),
        })
    }

    pub async fn shutdown(mut self) {
        drop(self.stop.take());
        let _ = (&mut self.task).await;
    }
}

impl Drop for ToolServer {
    fn drop(&mut self) {
        // Connections that are already open may live a little longer. Without
        // questions they are of no use.
        self.open.lock().clear();
    }
}

/// Access to the tools for one question. Ends when dropped.
pub struct Ticket {
    token: String,
    open: OpenQuestions,
}

impl Ticket {
    /// To be sent as `Authorization: Bearer <token>`.
    pub fn token(&self) -> &str {
        &self.token
    }
}

impl Drop for Ticket {
    fn drop(&mut self) {
        self.open.lock().remove(&self.token);
    }
}

impl fmt::Debug for Ticket {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Ticket(..)")
    }
}

/// Questions by token.
#[derive(Clone, Default)]
struct OpenQuestions(Arc<Mutex<HashMap<String, Arc<Question>>>>);

impl OpenQuestions {
    fn lock(&self) -> MutexGuard<'_, HashMap<String, Arc<Question>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl fmt::Debug for OpenQuestions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "OpenQuestions({})", self.lock().len())
    }
}

async fn attach_question(
    State(open): State<OpenQuestions>,
    mut request: Request,
    next: Next,
) -> Result<Response, StatusCode> {
    let question = request
        .headers()
        .get(AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .and_then(|token| open.lock().get(token).cloned())
        .ok_or(StatusCode::UNAUTHORIZED)?;
    request.extensions_mut().insert(question);
    Ok(next.run(request).await)
}
