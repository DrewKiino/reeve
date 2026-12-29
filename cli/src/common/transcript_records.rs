use serde::Deserialize;
use serde_json::value::RawValue;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordHead {
    #[serde(rename = "type")]
    pub record_type: Option<String>,
    pub subtype: Option<String>,
    pub timestamp: Option<String>,
    pub version: Option<String>,
    pub cwd: Option<String>,
    pub is_sidechain: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssistantRecord<'line> {
    pub request_id: Option<String>,
    pub request_ref: Option<String>,
    #[serde(borrow)]
    pub message: Option<Message<'line>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserRecord<'line> {
    pub uuid: Option<String>,
    pub is_meta: Option<bool>,
    pub is_compact_summary: Option<bool>,
    pub origin: Option<PromptOrigin>,
    pub prompt_source: Option<String>,
    pub entrypoint: Option<String>,
    #[serde(borrow)]
    pub tool_use_result: Option<&'line RawValue>,
    #[serde(borrow)]
    pub message: Option<Message<'line>>,
}

#[derive(Deserialize)]
pub struct PromptOrigin {
    pub kind: Option<String>,
}

#[derive(Deserialize)]
pub struct Message<'line> {
    pub id: Option<String>,
    pub model: Option<String>,
    pub stop_reason: Option<String>,
    pub usage: Option<TokenUsage>,
    #[serde(borrow)]
    pub content: Option<&'line RawValue>,
}

#[derive(Deserialize, Default)]
pub struct TokenUsage {
    pub input_tokens: Option<i64>,
    pub output_tokens: Option<i64>,
    pub cache_creation_input_tokens: Option<i64>,
    pub cache_read_input_tokens: Option<i64>,
    pub cache_creation: Option<CacheWriteByLifetime>,
    pub output_tokens_details: Option<OutputTokenDetails>,
}

#[derive(Deserialize, Default)]
pub struct CacheWriteByLifetime {
    pub ephemeral_5m_input_tokens: Option<i64>,
    pub ephemeral_1h_input_tokens: Option<i64>,
}

#[derive(Deserialize, Default)]
pub struct OutputTokenDetails {
    pub thinking_tokens: Option<i64>,
}

#[derive(Deserialize)]
pub struct ContentBlock<'line> {
    #[serde(rename = "type")]
    pub block_type: Option<String>,
    pub id: Option<String>,
    pub name: Option<String>,
    pub tool_use_id: Option<String>,
    pub is_error: Option<bool>,
    #[serde(borrow)]
    pub input: Option<&'line RawValue>,
    #[serde(borrow)]
    pub content: Option<&'line RawValue>,
    #[serde(borrow)]
    pub text: Option<&'line RawValue>,
    #[serde(borrow)]
    pub thinking: Option<&'line RawValue>,
}

#[derive(Deserialize)]
pub struct ToolInput {
    pub command: Option<String>,
    pub file_path: Option<String>,
    pub notebook_path: Option<String>,
}

#[derive(Deserialize)]
pub struct AgentLaunchInput {
    pub subagent_type: Option<String>,
    pub description: Option<String>,
    pub continue_agent: Option<String>,
}

#[derive(Deserialize)]
pub struct TextPart {
    pub text: Option<String>,
}

#[derive(Deserialize)]
pub struct WrittenInput {
    pub content: Option<String>,
    pub new_string: Option<String>,
    pub edits: Option<Vec<EditWritten>>,
}

#[derive(Deserialize)]
pub struct EditWritten {
    pub new_string: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentRecord<'line> {
    pub uuid: Option<String>,
    #[serde(borrow)]
    pub attachment: Option<AttachmentKind<'line>>,
    pub entrypoint: Option<String>,
    pub rendered_role: Option<String>,
    #[serde(borrow)]
    pub rendered: Option<Vec<RenderedPart<'line>>>,
}

#[derive(Deserialize)]
pub struct AttachmentKind<'line> {
    #[serde(rename = "type")]
    pub kind: Option<String>,
    #[serde(borrow)]
    pub prompt: Option<&'line RawValue>,
    pub origin: Option<PromptOrigin>,
    pub timestamp: Option<String>,
}

#[derive(Deserialize)]
pub struct RenderedPart<'line> {
    #[serde(borrow)]
    pub content: Option<&'line RawValue>,
}

#[derive(Deserialize)]
pub struct ApiRequestRecord {
    pub id: Option<String>,
    pub params: Option<ApiRequestParams>,
}

#[derive(Deserialize)]
pub struct ApiRequestParams {
    pub model: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompactBoundaryRecord {
    pub uuid: Option<String>,
    pub compact_metadata: Option<CompactMetadata>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompactMetadata {
    pub trigger: Option<String>,
    pub pre_tokens: Option<i64>,
    pub post_tokens: Option<i64>,
    pub duration_ms: Option<i64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TitleRecord {
    pub custom_title: Option<String>,
    pub ai_title: Option<String>,
}

#[derive(Deserialize)]
pub struct CostStateRecord {
    #[serde(rename = "totalCostUSD")]
    pub total_cost_usd: Option<f64>,
    #[serde(rename = "totalDuration")]
    pub total_duration_ms: Option<i64>,
    #[serde(rename = "totalAPIDuration")]
    pub total_model_duration_ms: Option<i64>,
    #[serde(rename = "totalToolDuration")]
    pub total_tool_duration_ms: Option<i64>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SubagentMeta {
    pub agent_type: Option<String>,
    pub description: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub spawn_depth: Option<i64>,
    pub tool_use_id: Option<String>,
}
