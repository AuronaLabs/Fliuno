//! Fliuno application protocol and persisted domain values. No runtime dependencies.
mod agent_login;
pub use agent_login::*;
mod approval;
pub use approval::*;
mod artifacts;
pub use artifacts::*;
mod context;
mod context_attribution;
mod project_checks;
mod project_guide;
pub use context::*;
pub use context_attribution::*;
pub use project_checks::*;
pub use project_guide::*;
mod policy;
pub use policy::*;
mod model_suppliers;
pub use model_suppliers::*;
mod model_usage;
pub use model_usage::*;
mod schema;
pub use schema::schema_bundle;
mod review;
pub use review::*;
mod run;
pub use run::*;
mod session;
pub use session::*;
mod task_cancel;
mod task_input;
mod task_plan;
mod task_queue;
pub use task_queue::*;
mod task_steering;
mod task_timeline;
pub use task_cancel::*;
pub use task_input::*;
pub use task_plan::*;
pub use task_steering::*;
pub use task_timeline::*;
mod task_changes;
mod task_summary;
mod task_watermarks;
mod terminal;
mod work;
mod workspace;
mod workspace_memory;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
pub use task_changes::*;
pub use task_summary::*;
pub use task_watermarks::*;
pub use terminal::*;
pub use work::*;
pub use workspace::*;
pub use workspace_memory::*;

pub const PROTOCOL_VERSION: &str = "0.1";
/// Includes the line delimiter on the application stdio transport.
pub const MAX_APP_REQUEST_BYTES: usize = 1024 * 1024;
pub const MAX_CLIENT_REQUEST_ID_BYTES: usize = 128;
pub const MAX_TOOL_INPUT_BYTES: usize = 256 * 1024;
pub const MAX_TOOL_INPUT_ROUNDS: u8 = 10;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Workspace {
    pub id: String,
    pub root: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Running,
    WaitingApproval,
    WaitingInput,
    Interrupted,
    Completed,
    Cancelled,
    Failed,
}

impl TaskStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::WaitingApproval => "waiting_approval",
            Self::WaitingInput => "waiting_input",
            Self::Interrupted => "interrupted",
            Self::Completed => "completed",
            Self::Cancelled => "cancelled",
            Self::Failed => "failed",
        }
    }

    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Cancelled | Self::Failed)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: Value,
}

pub const MAX_APPROVAL_EXECUTION_PLAN_BYTES: usize = 8 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Approval {
    pub id: String,
    pub task_id: String,
    pub call: ToolCall,
    /// Absent in legacy snapshots, which cannot authorize a new execution.
    #[serde(default)]
    pub authority: Option<String>,
    /// Bounded, host-produced review data frozen alongside this call.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub execution_plan: Option<Value>,
}

/// Public, resumable input requested by an in-flight approved tool call.
/// Opaque continuation state is stored by the kernel and is never exposed here.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ToolInputRequest {
    pub call_id: String,
    pub requests: Value,
    pub round: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalDecision {
    AllowOnce,
    Deny,
}

/// Host-registered execution target. Commands and credentials never enter RPC.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum TaskBackend {
    #[default]
    Model,
    ExternalAgent {
        agent_id: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AgentSpec {
    pub id: String,
    pub protocol: String,
    pub isolation: String,
    #[serde(default)]
    pub workspace_access: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AgentIdParams {
    pub agent_id: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AgentSessionListParams {
    pub agent_id: String,
    #[serde(default)]
    pub cursor: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AgentSessionListLookupParams {
    pub request_id: String,
}

#[derive(Debug, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct AgentSessionListAccepted {
    pub request_id: String,
}

#[derive(Debug, Serialize, JsonSchema)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum AgentSessionListState {
    Pending,
    Complete { page: AgentSessionPage },
    Failed { reason: AgentSessionListFailure },
}

#[derive(Clone, Copy, Debug, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AgentSessionListFailure {
    Unsupported,
    Rejected,
    Unavailable,
    InvalidPage,
}

#[derive(Debug, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct AgentSessionPage {
    pub sessions: Vec<AgentSessionDescriptor>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct AgentSessionDescriptor {
    pub session_id: String,
    pub cwd: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub additional_directories: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
}

/// Locally available operations for one configured backend. A particular task
/// and peer still have to meet the operation's protocol preconditions.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AgentCapabilities {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub agent_session_listing: bool,
    pub remote_task_checks: bool,
    pub remote_task_watch: bool,
    pub remote_task_continuation: bool,
    pub agent_session_continuation: bool,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AgentApprovalSource {
    #[default]
    AgentPermission,
    HostTool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AgentHostToolStatus {
    AwaitingApproval,
    Approved,
    Running,
    Succeeded,
    Denied,
    Failed,
    OutcomeUnknown,
    Closed,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AgentHostTool {
    pub id: String,
    pub call: ToolCall,
    pub status: AgentHostToolStatus,
    pub output: Option<Value>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AgentApproval {
    pub id: String,
    pub run_id: String,
    pub permission_id: String,
    #[serde(default)]
    pub source: AgentApprovalSource,
    /// Untrusted, read-only peer context. Never interpreted as host authority.
    pub request: Value,
    pub allow_once_available: bool,
    pub expires_at_unix_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AgentStopReason {
    EndTurn,
    Refusal,
    MaxTokens,
    MaxTurnRequests,
    Cancelled,
    Failed,
    Rejected,
    InputRequired,
    AuthRequired,
    RemotePreflightFailed,
}

/// Credential-free evidence from an external agent's authentication stage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AgentAuthenticationState {
    Required,
    TerminalRequired,
    MethodUnavailable,
    Started,
    Succeeded,
    Rejected,
    Cancelled,
    OutcomeUnknown,
}

/// Neutral remote execution evidence, separate from the local task lifecycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AgentTaskState {
    Submitted,
    Working,
    Completed,
    Failed,
    Cancelled,
    Rejected,
    InputRequired,
    AuthRequired,
}
impl AgentTaskState {
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Completed | Self::Failed | Self::Cancelled | Self::Rejected
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AgentRemoteTask {
    pub id: String,
    pub context_id: Option<String>,
    pub state: AgentTaskState,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RemoteContinuation {
    pub source_task_id: String,
    pub expected: AgentRemoteTask,
    /// True once the adapter has permission to send, even if it has no reply.
    pub submission_started: bool,
}

/// An explicit new turn on an existing Agent session. Its ID comes from a
/// settled task under the same registration and local session.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AgentSessionContinuation {
    pub source_task_id: String,
    pub agent_session_id: String,
    /// True once the next prompt may have been dispatched.
    pub submission_started: bool,
}

/// A point-in-time check, separate from the original run's recorded outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum RemoteTaskCheckOutcome {
    Observed { state: AgentTaskState },
    Unavailable,
    IdentityMismatch,
    StateConflict,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RemoteTaskCheckAccepted {
    pub check_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RemoteTaskCheckLookupParams {
    pub task_id: String,
    pub check_id: String,
}

pub const MAX_REMOTE_TASK_WATCH_MS: u64 = 5_000;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RemoteTaskCheckParams {
    pub task_id: String,
    /// Wait for a status change to a known remote task, up to this deadline.
    #[serde(default)]
    #[schemars(range(min = 1, max = MAX_REMOTE_TASK_WATCH_MS))]
    pub wait_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AgentArtifactLink {
    pub source_id: String,
    /// Zero-based position in the original remote container, if projected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part_index: Option<u32>,
    pub artifact_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AgentRun {
    pub id: String,
    pub finished: bool,
    pub session_id: Option<String>,
    pub outcome_unknown: bool,
    pub stop_reason: Option<AgentStopReason>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub authentication: Option<AgentAuthenticationState>,
    pub text: String,
    pub update_count: u32,
    pub recorded_bytes: u64,
    pub permission_count: u32,
    pub pending_approvals: Vec<AgentApproval>,
    #[serde(default)]
    pub host_tools: Vec<AgentHostTool>,
    #[serde(default)]
    pub remote_task: Option<AgentRemoteTask>,
    #[serde(default)]
    pub artifacts: Vec<AgentArtifactLink>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "role",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum Message {
    User {
        text: String,
    },
    UserParts {
        parts: Vec<UserContentPart>,
    },
    ToolCall {
        call: ToolCall,
    },
    ToolResult {
        call_id: String,
        output: Value,
    },
    Assistant {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        identity: Option<ReplyIdentity>,
    },
    /// Opaque output needed to replay provider reasoning/tool-use blocks exactly.
    ProviderReplay {
        provider: String,
        data: Value,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReplyIdentity {
    pub supplier: String,
    pub model: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Task {
    pub id: String,
    pub session_id: String,
    pub status: TaskStatus,
    pub messages: Vec<Message>,
    /// None for pre-context snapshots; legacy retries retain their original input.
    #[serde(default)]
    pub context: Option<TaskContext>,
    /// Request projection omits frozen workspace memory after a budget rejection.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub context_memory_omitted_for_budget: bool,
    pub pending_approval: Option<Approval>,
    #[serde(default)]
    pub in_flight_tool: Option<ToolCall>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_tool_input: Option<ToolInputRequest>,
    /// A restart/timeout can leave the model request result and billing unknown.
    #[serde(default)]
    pub model_outcome_unknown: bool,
    /// Display identity captured with the latest dispatched model attempt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_reply_identity: Option<ReplyIdentity>,
    pub output: Option<String>,
    pub model_steps: u32,
    /// An explicit attempt limit supplied at task creation. Absent model tasks use 8.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 1, max = MAX_TASK_MODEL_STEPS))]
    pub max_model_steps: Option<u32>,
    #[serde(default)]
    pub backend: TaskBackend,
    /// Host registration captured at creation for a queued external-agent task.
    #[serde(default)]
    pub backend_authority: Option<String>,
    #[serde(default)]
    pub agent_run: Option<AgentRun>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_continuation: Option<RemoteContinuation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_session_continuation: Option<AgentSessionContinuation>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskSummary {
    pub id: String,
    pub session_id: String,
    pub status: TaskStatus,
    pub backend: TaskBackend,
    /// At most 160 Unicode characters from the first user message.
    pub input_preview: String,
    pub pending_approval_count: u32,
    pub model_outcome_unknown: bool,
    pub agent_outcome_unknown: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Artifact {
    pub id: String,
    pub task_id: String,
    pub title: String,
    pub media_type: String,
    #[serde(flatten)]
    pub body: ArtifactBody,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ArtifactSummary {
    pub id: String,
    pub task_id: String,
    pub title: String,
    pub media_type: String,
    pub content_bytes: u64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub binary: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ArtifactListParams {
    pub task_id: String,
    #[serde(default)]
    pub after: u64,
    #[serde(default = "default_limit")]
    pub limit: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ArtifactGetParams {
    pub task_id: String,
    pub artifact_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ModelInputCountMode {
    JsonBytesEstimate,
    Provider,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ModelInputCountCoverage {
    SerializedJsonBytes,
    ProviderRequest,
    ProviderProjection,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ModelBudgetSource {
    Configured,
    ProviderMetadata,
}

/// Host configuration for each model request, independent of task history caps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModelBudget {
    pub window_tokens: u32,
    pub max_input_tokens: Option<u32>,
    pub max_input_bytes: Option<u32>,
    pub max_output_tokens: u32,
    pub count_mode: ModelInputCountMode,
    pub count_coverage: ModelInputCountCoverage,
    pub safety_margin_tokens: u32,
    pub source: ModelBudgetSource,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ModelBudgetLimit {
    LocalJsonBytes,
    ProviderInputTokens,
    GenerationRequestBytes,
    CountRequestBytes,
}

/// Numeric evidence for a request rejected before dispatching generation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModelBudgetRejection {
    pub kind: ModelBudgetLimit,
    pub limit: u64,
    pub observed: u64,
    pub observed_is_lower_bound: bool,
    pub transport_limit_bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub serialized_generation_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub budget: Option<ModelBudget>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normalized_input_bytes: Option<ModelBudgetInputBytes>,
}

/// Compact JSON sizes of independent input fragments before adapter encoding.
/// They are useful for attribution but do not sum to the wire byte or token count.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModelBudgetInputBytes {
    pub history: u64,
    pub memory: u64,
    pub current_text: u64,
    pub current_media: u64,
    pub tool_definitions: u64,
    pub tool_results: u64,
    pub provider_replay: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ModelInputType {
    Text,
    Image,
    Pdf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ModelCapabilitiesSource {
    Configured,
    ProviderMetadata,
    ProviderAdapter,
}

/// Unified provider capabilities reported to the host at initialization.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModelCapabilities {
    pub provider: String,
    pub model: String,
    pub model_source: ModelCapabilitiesSource,
    pub supported_input_types: Vec<ModelInputType>,
    pub input_types_source: ModelCapabilitiesSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub budget: Option<ModelBudget>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_effort: Option<String>,
    /// The kernel can summarize completed history after an input-budget rejection.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub automatic_context_compaction: bool,
    /// Time this capability snapshot was assembled by the running kernel.
    pub refreshed_at_ms: u64,
}

/// A profile configured in the local app-server settings. None refers to [model].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModelProfileEntry {
    pub profile: Option<String>,
    pub provider: String,
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_effort: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModelProfileList {
    pub active: ModelProfileEntry,
    pub profiles: Vec<ModelProfileEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModelProfileSelectParams {
    #[schemars(required, schema_with = "nullable_model_profile")]
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub profile: Option<String>,
    /// Explicitly load the saved config even when this profile is already active.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reload: bool,
    /// Override the saved effort for this running workbench. "default" leaves
    /// the request effort unset; "none" is an explicit provider setting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_override: Option<String>,
    /// Binds an override to the settings revision shown in its picker.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings_revision: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModelProfileEditGetParams {
    /// Null edits the base [model].
    #[schemars(required, schema_with = "nullable_model_profile")]
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub profile: Option<String>,
    /// When true, consult the provider's catalog without issuing a generation request.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub discover_reasoning: bool,
}

/// Saved profile values for an editor. Never includes a credential reference.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModelProfileEditView {
    pub profile: ModelProfileEntry,
    pub revision: String,
    /// Values understood by this adapter, not verified model capabilities.
    pub configurable_efforts: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModelProfileEditParams {
    #[schemars(required, schema_with = "nullable_model_profile")]
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub profile: Option<String>,
    pub revision: String,
    pub model: String,
    /// Null restores the provider default.
    #[schemars(required, schema_with = "nullable_model_profile")]
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub reasoning_effort: Option<String>,
}

/// Which user-owned profile a trusted local client is managing.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum ModelProfileConnectionTarget {
    Base,
    Existing { profile: String },
    New { profile: String },
}

/// The API key is write-only. Credential references never appear in views.
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum ModelProfileCredentialInput {
    Keep,
    Managed {
        #[schemars(length(min = 1, max = 8192))]
        key: String,
    },
    File {
        #[schemars(length(min = 1, max = 4096))]
        path: String,
    },
    None,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModelProfileConnectionDraft {
    pub provider: String,
    pub protocol: String,
    #[schemars(length(max = 4096))]
    pub base_url: Option<String>,
    pub credential: ModelProfileCredentialInput,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModelProfileConnectionGetParams {
    pub target: ModelProfileConnectionTarget,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModelProfileConnectionSaveParams {
    pub target: ModelProfileConnectionTarget,
    pub revision: String,
    pub model: String,
    pub reasoning_effort: Option<String>,
    pub connection: ModelProfileConnectionDraft,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModelProfileConnectionPreviewParams {
    pub target: ModelProfileConnectionTarget,
    pub revision: String,
    pub connection: ModelProfileConnectionDraft,
    pub cursor: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModelProfileConnectionView {
    pub revision: String,
    pub provider: Option<String>,
    pub protocol: Option<String>,
    pub base_url: Option<String>,
    pub model: Option<String>,
    pub reasoning_effort: Option<String>,
    pub credential: ModelProfileCredentialStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ModelProfileCredentialStatus {
    Unconfigured,
    Configured,
    Keyless,
}

/// The startup preference from the settings file, independent of the active provider.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModelProfileDefault {
    /// Null selects the base [model] at startup.
    #[schemars(required, schema_with = "nullable_model_profile")]
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub profile: Option<String>,
}

fn nullable_model_profile(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
    generator.subschema_for::<Option<String>>()
}

/// A model advertised by the configured provider endpoint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProviderModel {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    /// Maximum advertised input size in tokens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_input_tokens: Option<u32>,
    /// Maximum advertised output size in tokens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_output_tokens: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supports_thinking: Option<bool>,
    /// Levels explicitly advertised as supported. None means no level data.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_efforts: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProviderModelPage {
    pub provider: String,
    pub models: Vec<ProviderModel>,
    pub next_cursor: Option<String>,
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProviderModelListParams {
    /// Omit for the active profile. Use an explicit profile ID to browse another.
    pub profile: Option<String>,
    pub cursor: Option<String>,
    /// Request the base [model] rather than the active profile.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub base_profile: bool,
    /// When editing, query the same configuration revision the editor loaded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
}

/// Result of previewing one catalog page with a draft profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModelCatalogPreview {
    pub catalog: ModelCatalogStatus,
    pub catalog_access: ModelCatalogAccess,
    pub http_status: Option<u16>,
    pub page: Option<ProviderModelPage>,
}

pub const MAX_MODEL_CATALOG_PREVIEW_BYTES: u64 = 512 * 1024;

/// A read-only check of a locally configured model and its catalog endpoint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModelConnectionCheck {
    pub configuration: ModelConfigurationStatus,
    pub configuration_issue: Option<String>,
    pub credentials: ModelCredentialsStatus,
    pub catalog_access: ModelCatalogAccess,
    pub catalog: ModelCatalogStatus,
    pub model_presence: ModelPresence,
    pub http_status: Option<u16>,
    pub pages_checked: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<ModelReasoningCheck>,
}

/// Reasoning evidence from the catalog, independent of generation support.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModelReasoningCheck {
    pub configured_effort: Option<String>,
    pub supports_thinking: Option<bool>,
    pub advertised_efforts: Option<Vec<String>>,
    pub effort_status: ModelReasoningEffortStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ModelReasoningEffortStatus {
    ProviderDefault,
    Advertised,
    /// The catalog advertised effort metadata but did not list this value.
    NotAdvertised,
    /// No per-effort metadata was available for the selected model.
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ModelConfigurationStatus {
    Ready,
    MissingModel,
    Invalid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ModelCredentialsStatus {
    NotChecked,
    Ready,
    NotRequired,
    Unavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ModelCatalogAccess {
    Unverified,
    /// The endpoint served a catalog page with the supplied credential.
    Accepted,
    Unauthorized,
    Forbidden,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ModelCatalogStatus {
    NotChecked,
    Available,
    Unavailable,
    TimedOut,
    TransportError,
    InvalidResponse,
    HttpError,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ModelPresence {
    NotChecked,
    NotSelected,
    Present,
    NotListed,
    Incomplete,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModelConnectionCheckParams {
    /// Omit for the active profile. Use a profile ID to check another one.
    pub profile: Option<String>,
    /// Check the base [model] even when a named profile is active.
    #[serde(default)]
    pub base_profile: bool,
}

/// Token count performed immediately before dispatching one model request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModelInputPreflight {
    pub provider: String,
    pub model: String,
    pub count_coverage: ModelInputCountCoverage,
    pub estimated_input_tokens: u64,
    pub safety_margin_tokens: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ModelPreflightUsageStatus {
    Matched,
    Missing,
    ProviderMismatch,
}

/// Token counts reported by the provider for one model step.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModelUsage {
    pub provider: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cached_input_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_output_tokens: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum EventKind {
    TaskStarted,
    AgentStarted {
        run_id: String,
        agent_id: String,
    },
    AgentSessionOpened {
        run_id: String,
        session_id: String,
    },
    AgentAuthenticationChanged {
        run_id: String,
        state: AgentAuthenticationState,
    },
    AgentUpdate {
        run_id: String,
        update: Value,
    },
    AgentRemoteTaskUpdated {
        run_id: String,
        task: AgentRemoteTask,
    },
    AgentRemoteContinuationSending {
        run_id: String,
    },
    AgentRemoteTaskChecked {
        run_id: String,
        check_id: String,
        outcome: RemoteTaskCheckOutcome,
    },
    AgentApprovalRequested {
        approval: AgentApproval,
    },
    /// Durable intent; delivery to the peer is not guaranteed after a crash.
    AgentApprovalResolved {
        run_id: String,
        approval_id: String,
        decision: ApprovalDecision,
    },
    AgentApprovalClosed {
        run_id: String,
        approval_id: String,
    },
    AgentFinished {
        run_id: String,
        stop_reason: Option<AgentStopReason>,
        outcome_unknown: bool,
    },
    AgentHostToolRequested {
        run_id: String,
        operation: AgentHostTool,
    },
    AgentHostToolStarted {
        run_id: String,
        request_id: String,
    },
    AgentHostToolCompleted {
        run_id: String,
        request_id: String,
        status: AgentHostToolStatus,
        output: Option<Value>,
        error: Option<String>,
    },
    ModelStarted {
        step: u32,
    },
    ContextMemoryOmittedForBudget {
        rejected_step: u32,
        memory_count: u32,
    },
    ContextToolOutputsReduced {
        rejected_step: u32,
        output_count: u32,
    },
    ContextCompactionScheduled {
        rejected_step: u32,
    },
    ContextCompacted {
        step: u32,
        sources: Vec<ContextSummarySource>,
    },
    ModelUsageReported {
        step: u32,
        usage: ModelUsage,
    },
    ModelBudgetRejected {
        step: u32,
        summarization: bool,
        report: ModelBudgetRejection,
    },
    ModelPreflightObserved {
        step: u32,
        provider: String,
        model: String,
        count_coverage: ModelInputCountCoverage,
        estimated_input_tokens: u64,
        safety_margin_tokens: u32,
        usage_status: ModelPreflightUsageStatus,
        observed_input_tokens: Option<u64>,
        usage_provider: Option<String>,
        undercount_tokens: Option<u64>,
        margin_exceeded: Option<bool>,
    },
    TaskSteeringAccepted {
        client_request_id: String,
        expected_sequence: u64,
        instruction: String,
    },
    TaskSteeringAttached {
        step: u32,
        client_request_ids: Vec<String>,
    },
    TaskOutcomeReconciled {
        reconciliation: TaskReconciliation,
    },
    ArtifactRevisionLinked {
        revision: ArtifactRevision,
    },
    TaskPlanUpdated {
        plan: TaskPlan,
    },
    ToolAuthorizedForInteraction {
        approval_id: String,
        call_id: String,
    },
    TaskDraftSaved {
        step: u32,
    },
    ApprovalRequested {
        approval: Approval,
    },
    ApprovalResolved {
        approval_id: String,
        decision: ApprovalDecision,
    },
    ToolAuthorizedByPolicy {
        approval_id: String,
        call_id: String,
        rule_id: String,
    },
    /// Malformed model proposal, rejected before approval or any execution.
    ToolProposalRejected {
        call_id: String,
        tool_name: String,
        code: String,
        message: String,
    },
    ToolCompleted {
        call_id: String,
        output: Value,
    },
    ToolStarted {
        call: ToolCall,
    },
    ToolInputRequired {
        call_id: String,
        requests: Value,
        round: u8,
    },
    ToolInputResolved {
        call_id: String,
        request_id: String,
    },
    ToolOutcomeUnknown {
        call_id: String,
        message: String,
        output: Option<Value>,
    },
    ArtifactCreated {
        artifact_id: String,
    },
    TaskCompleted {
        text: String,
    },
    TaskCancelled,
    TaskFailed {
        message: String,
    },
    TaskInterrupted,
    ModelOutcomeUnknown {
        step: u32,
    },
    TaskResumed,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Event {
    pub sequence: u64,
    pub task_id: String,
    pub data: EventKind,
}

/// Volatile model text preview. It is not stored in the durable event log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum ModelProgress {
    TextDelta {
        task_id: String,
        step: u32,
        text: String,
    },
    Reset {
        task_id: String,
        step: u32,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InitializeParams {
    pub protocol_version: String,
    pub client_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkspaceOpenParams {
    pub root: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkspaceIdParams {
    pub workspace_id: String,
}

/// Existing model tasks without an override keep this attempt limit.
pub const DEFAULT_TASK_MODEL_STEPS: u32 = 8;
/// Explicit host limits may give new tasks more room without changing old tasks.
pub const MAX_TASK_MODEL_STEPS: u32 = 32;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskStartParams {
    pub session_id: String,
    pub input: TaskInput,
    /// Append immutable UTF-8 text, image or PDF artifacts from the same session in this order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(length(max = MAX_TASK_ARTIFACT_INPUTS))]
    pub artifact_inputs: Vec<ArtifactGetParams>,
    #[serde(default)]
    pub client_request_id: Option<String>,
    #[serde(default)]
    pub backend: TaskBackend,
    #[serde(default)]
    pub context: Option<ContextOptions>,
    /// Model tasks only. Limits attempts, including uncertain requests.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 1, max = MAX_TASK_MODEL_STEPS))]
    pub max_model_steps: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskRequestLookupParams {
    pub session_id: String,
    pub client_request_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskContinueRemoteParams {
    pub task_id: String,
    pub input: String,
    pub client_request_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskContinueAgentSessionParams {
    pub task_id: String,
    pub input: String,
    pub client_request_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ListParams {
    #[serde(default)]
    pub after: u64,
    #[serde(default = "default_limit")]
    pub limit: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskListParams {
    pub session_id: String,
    #[serde(default)]
    pub after: u64,
    #[serde(default = "default_limit")]
    pub limit: u32,
    /// Compact items array byte target. A larger first task still advances the cursor.
    #[serde(default)]
    pub target_bytes: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskSummaryListParams {
    pub session_id: String,
    /// The after cursor follows this ordering. Omit for ascending creation order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<TaskSummaryOrder>,
    #[serde(default)]
    pub status: Option<TaskStatus>,
    #[serde(default)]
    pub after: u64,
    #[serde(default = "default_limit")]
    pub limit: u32,
    /// Compact items array byte target. A larger first summary still advances the cursor.
    #[serde(default)]
    pub target_bytes: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkspaceTaskSummaryListParams {
    pub workspace_id: String,
    /// The after cursor follows this ordering. Omit for ascending creation order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<TaskSummaryOrder>,
    #[serde(default)]
    pub status: Option<TaskStatus>,
    #[serde(default)]
    pub after: u64,
    #[serde(default = "default_limit")]
    pub limit: u32,
    /// Compact items array byte target. A larger first summary still advances the cursor.
    #[serde(default)]
    pub target_bytes: Option<u32>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "WorkspaceTaskSummaryOrder")]
pub enum TaskSummaryOrder {
    #[default]
    OldestFirst,
    NewestFirst,
}

// Retain the existing public name for workspace-only callers.
pub use TaskSummaryOrder as WorkspaceTaskSummaryOrder;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ObjectPage<T> {
    pub items: Vec<T>,
    pub next_after: u64,
    pub has_more: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskIdParams {
    pub task_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskResumeParams {
    pub task_id: String,
    #[serde(default)]
    pub retry_uncertain_model_step: bool,
}

/// Current policy decision for an explicit resume. It reserves no work.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TaskResumeDisposition {
    Ready,
    RetryUncertainModelStep,
    NotInterrupted,
    RemoteContinuation,
    AgentAlreadyStarted,
    AgentUnavailable,
    AgentRegistrationChanged,
    ToolOutcomeUnknown,
    ModelStepBudgetExhausted,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskResumeStatus {
    pub task_id: String,
    pub status: TaskStatus,
    pub disposition: TaskResumeDisposition,
    /// None for external agents; zero when a model task cannot make another attempt.
    pub remaining_model_steps: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ApprovalRespondParams {
    pub task_id: String,
    pub approval_id: String,
    pub decision: ApprovalDecision,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ToolInputRespondParams {
    pub task_id: String,
    pub call_id: String,
    /// Idempotency key for retrying this exact user response.
    pub request_id: String,
    pub responses: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EventGetParams {
    /// A positive global event sequence, as returned by replay or a live event.
    pub sequence: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EventsListParams {
    pub task_id: String,
    #[serde(default)]
    pub after: u64,
    #[serde(default)]
    pub through: Option<u64>,
    #[serde(default = "default_limit")]
    pub limit: u32,
    /// Target size of the compact events array. A single larger event still advances the cursor.
    #[serde(default)]
    pub target_bytes: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EventsListAllParams {
    #[serde(default)]
    pub after: u64,
    #[serde(default)]
    pub through: Option<u64>,
    #[serde(default = "default_limit")]
    pub limit: u32,
    #[serde(default)]
    pub target_bytes: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EventsListSessionParams {
    pub session_id: String,
    #[serde(default)]
    pub after: u64,
    #[serde(default)]
    pub through: Option<u64>,
    #[serde(default = "default_limit")]
    pub limit: u32,
    #[serde(default)]
    pub target_bytes: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EventsListWorkspaceParams {
    pub workspace_id: String,
    #[serde(default)]
    pub after: u64,
    #[serde(default)]
    pub through: Option<u64>,
    #[serde(default = "default_limit")]
    pub limit: u32,
    #[serde(default)]
    pub target_bytes: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EventsSetScopeParams {
    /// If supplied, reject subscription changes when this cursor is ahead of the database.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<u64>,
    /// Request one compact watermark notification per matching commit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub watermark_only: Option<bool>,

    #[serde(default)]
    pub task_id: Option<String>,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub workspace_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EventSubscription {
    /// Replay through this sequence. Live notifications cover later events.
    pub through_sequence: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EventWatermark {
    pub through_sequence: u64,
}

fn default_limit() -> u32 {
    100
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EventsPage {
    pub events: Vec<Event>,
    pub next_after: u64,
    pub has_more: bool,
}
