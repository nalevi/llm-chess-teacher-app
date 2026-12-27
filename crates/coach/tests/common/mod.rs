use chess_core::GamePosition;
use coach::ToolServer;
use rmcp::{
    RoleClient, ServiceExt,
    model::{CallToolRequestParams, CallToolResult},
    service::RunningService,
    transport::{
        StreamableHttpClientTransport, streamable_http_client::StreamableHttpClientTransportConfig,
    },
};
use serde_json::{Value, json};

pub fn after(moves: &str) -> GamePosition {
    let mut p = GamePosition::new();
    p.play_all(moves).unwrap();
    p
}

/// A real MCP client, connected with one question's token.
pub struct Client(RunningService<RoleClient, ()>);

impl Client {
    pub async fn connect(server: &ToolServer, token: &str) -> Self {
        let config = StreamableHttpClientTransportConfig::with_uri(server.url()).auth_header(token);
        let transport = StreamableHttpClientTransport::from_config(config);
        Self(().serve(transport).await.unwrap())
    }

    pub async fn tool_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .0
            .list_all_tools()
            .await
            .unwrap()
            .into_iter()
            .map(|t| t.name.to_string())
            .collect();
        names.sort();
        names
    }

    pub async fn try_call(&self, tool: &str, arguments: Value) -> Result<CallToolResult, String> {
        let mut params = CallToolRequestParams::new(tool.to_owned());
        if let Value::Object(map) = arguments {
            params = params.with_arguments(map);
        }
        self.0.call_tool(params).await.map_err(|e| e.to_string())
    }

    /// The text of the answer, and whether the tool reported an error.
    pub async fn call(&self, tool: &str, arguments: Value) -> (String, bool) {
        let result = self.try_call(tool, arguments).await.unwrap();
        let text = &result.content[0].as_text().unwrap().text;
        (text.clone(), result.is_error.unwrap_or(false))
    }

    pub async fn analyze(&self, lines: &[&str]) -> (String, bool) {
        self.call("analyze_moves", json!({ "lines": lines })).await
    }
}
