//! Synchronous Slack Web API client (`ureq` + `native-tls`).
//!
//! CRITICAL SLACK PROTOCOL RULE:
//! - `auth.test`, `apps.connections.open`, `conversations.open`, `users.info`,
//!   `users.list`, `users.getPresence`, `conversations.list`, `conversations.info`,
//!   `conversations.history`, `conversations.replies`, and `files.getUploadURLExternal`
//!   MUST be sent with `Content-Type: application/x-www-form-urlencoded` (Slack rejects
//!   JSON bodies on these endpoints!).
//! - `chat.postMessage`, `chat.update`, `views.open`, `reactions.add`,
//!   `reactions.remove`, `assistant.threads.setStatus`,
//!   `files.completeUploadExternal`, `canvases.create`, and `canvases.access.set`
//!   use JSON + `Authorization: Bearer`.
//! - External file uploads (`upload_bytes_to_external_url`) MUST send raw bytes
//!   with ZERO `Authorization` header and `redirects(0)`.

use std::fmt;
use std::io::Read;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};

use crate::slack::policy::sanitize_outbound;
use crate::slack::redact_text;

/// Default Slack Web API base URL.
pub const DEFAULT_API_BASE: &str = "https://slack.com/api";
/// Debug-only environment variable overriding the Slack API base URL for loopback mock tests.
pub const TEST_API_BASE_ENV: &str = "CC_MOSS_SLACK_API_BASE";
/// Maximum `Retry-After` delay (seconds) honored automatically on transient HTTP 429
/// for idempotent read endpoints; larger delays surface immediately to caller backoff.
const MAX_429_RETRY_AFTER_SECS: u64 = 10;
/// Maximum automatic retry attempts on transient HTTP 429 for idempotent read endpoints.
const MAX_429_READ_RETRIES: usize = 2;

fn is_idempotent_read_method(method: &str) -> bool {
    matches!(
        method,
        "auth.test"
            | "users.info"
            | "users.list"
            | "conversations.list"
            | "conversations.info"
            | "conversations.members"
            | "conversations.replies"
            | "conversations.history"
            | "conversations.open"
            | "chat.getPermalink"
    )
}

/// Result of `auth.test`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AuthTestResponse {
    pub team_id: String,
    pub team: String,
    pub user_id: String,
    pub user: String,
    pub bot_id: Option<String>,
    /// Normalized lowercase bot scopes parsed from Slack's `X-OAuth-Scopes` response header.
    pub oauth_scopes: Vec<String>,
}

impl AuthTestResponse {
    /// True when Slack's `X-OAuth-Scopes` response header includes BOTH `files:read` and `files:write`.
    pub fn has_file_scopes(&self) -> bool {
        self.oauth_scopes.iter().any(|s| s == "files:read")
            && self.oauth_scopes.iter().any(|s| s == "files:write")
    }
}

/// Result of `apps.connections.open`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionsOpenResponse {
    pub url: String,
}

/// Result of `conversations.open`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationOpenResponse {
    pub channel_id: String,
}

/// Result of `users.info`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UserInfoResponse {
    pub id: String,
    pub username: Option<String>,
    pub display_name: Option<String>,
    pub real_name: Option<String>,
    pub avatar_url: Option<String>,
    pub tz: Option<String>,
    pub tz_offset: Option<i32>,
    pub status_emoji: Option<String>,
    pub status_text: Option<String>,
}

/// Result of `users.getPresence`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PresenceResponse {
    pub presence: String,
    pub online: Option<bool>,
    pub auto_away: Option<bool>,
    pub manual_away: Option<bool>,
}

/// Hard size cap when caching the Slack bot avatar locally (2 MiB).
pub const BOT_AVATAR_MAX_BYTES: usize = 2 * 1024 * 1024;

/// One Slack workspace member returned by `users.list`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkspaceUser {
    pub id: String,
    pub username: Option<String>,
    pub display_name: Option<String>,
    pub real_name: Option<String>,
    pub title: Option<String>,
    pub timezone: Option<String>,
    pub tz_offset: Option<i32>,
    pub status_emoji: Option<String>,
    pub status_text: Option<String>,
    pub avatar_url: Option<String>,
    pub is_bot: bool,
    pub deleted: bool,
}

impl WorkspaceUser {
    /// True when this entry represents an active human member (excluding deleted
    /// accounts, bots/app users, and Slack's built-in `USLACKBOT`).
    pub fn is_active_human(&self) -> bool {
        !self.deleted
            && !self.is_bot
            && !self.id.is_empty()
            && !self.id.eq_ignore_ascii_case("USLACKBOT")
    }
}

/// Paginated result of `users.list`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsersListResponse {
    pub members: Vec<WorkspaceUser>,
    pub next_cursor: Option<String>,
}

/// Channel / private group summary returned by `conversations.list` and `conversations.info`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChannelSummary {
    pub id: String,
    pub name: String,
    pub topic: Option<String>,
    pub purpose: Option<String>,
    pub is_private: bool,
    pub is_member: Option<bool>,
    pub num_members: Option<u64>,
}

/// Paginated result of `conversations.list`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationsListResponse {
    pub channels: Vec<ChannelSummary>,
    pub next_cursor: Option<String>,
}

/// Result of `conversations.info`.
pub type ConversationInfoResponse = ChannelSummary;

/// Paginated member user IDs returned by `conversations.members`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConversationsMembersResponse {
    pub members: Vec<String>,
    pub next_cursor: Option<String>,
}

/// One message returned by `conversations.replies`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadMessage {
    pub ts: String,
    pub user_id: Option<String>,
    pub bot_id: Option<String>,
    pub text: String,
}

/// Metadata summary for a Slack file attached to a history message (metadata only; never downloads bytes).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SlackFileSummary {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mimetype: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
}

/// One message returned by `conversations.history` or paginated `conversations.replies`.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SlackReplyMessage {
    pub ts: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread_ts: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bot_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subtype: Option<String>,
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<SlackFileSummary>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments_summary: Vec<String>,
}

/// Paginated page returned by `conversations.history` or `conversations.replies`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SlackHistoryPage {
    pub messages: Vec<SlackReplyMessage>,
    pub has_more: bool,
    pub next_cursor: Option<String>,
}

/// Payload for `chat.postMessage`.
#[derive(Debug, Clone)]
pub struct PostMessageRequest {
    pub channel: String,
    pub text: String,
    pub thread_ts: Option<String>,
    pub blocks: Option<Vec<Value>>,
}

/// Result of `chat.postMessage`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PostMessageResponse {
    pub channel: String,
    pub ts: String,
}

/// Payload for `chat.update`.
#[derive(Debug, Clone)]
pub struct UpdateMessageRequest {
    pub channel: String,
    pub ts: String,
    pub text: String,
    pub blocks: Option<Vec<Value>>,
}

/// Result of `files.getUploadURLExternal`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UploadUrlResponse {
    pub upload_url: String,
    pub file_id: String,
}

/// One uploaded file entry passed to `files.completeUploadExternal`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompleteUploadFile {
    pub id: String,
    pub title: String,
}

/// Mutually exclusive comment/blocks attachment for `files.completeUploadExternal`.
///
/// Slack silently drops `blocks` whenever `initial_comment` is also present;
/// encoding the choice as an enum makes sending both impossible at compile time.
#[derive(Debug, Clone, PartialEq)]
pub enum UploadComment {
    None,
    InitialComment(String),
    Blocks(Vec<Value>),
}

/// Payload for `files.completeUploadExternal`.
#[derive(Debug, Clone)]
pub struct CompleteUploadRequest {
    pub files: Vec<CompleteUploadFile>,
    pub channel_id: String,
    pub thread_ts: Option<String>,
    pub comment: UploadComment,
}

/// Result of `files.completeUploadExternal`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompleteUploadResponse {
    pub file_ids: Vec<String>,
}

/// Result of `canvases.create`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CanvasCreateResponse {
    pub canvas_id: String,
    pub url: Option<String>,
}

/// Errors returned by [`SlackApi`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SlackApiError {
    SlackErrorCode(String),
    RateLimited { retry_after_secs: u64 },
    Transport(String),
    Decode(String),
}

/// Separator used when diagnostic `detail` / `response_metadata.messages` text is
/// appended to a `SlackApiError::SlackErrorCode` payload.
const SLACK_ERROR_DETAIL_MARKER: &str = " (detail: ";

/// Extract the canonical Slack error code prefix from a raw `SlackErrorCode` string
/// (stripping any trailing ` (detail: ...)` diagnostic annotation).
pub fn base_slack_error_code(raw: &str) -> &str {
    raw.split(SLACK_ERROR_DETAIL_MARKER)
        .next()
        .unwrap_or(raw)
        .trim()
}

impl SlackApiError {
    /// Return the canonical Slack error code (without any appended `(detail: ...)` suffix)
    /// when this error is a [`SlackApiError::SlackErrorCode`].
    pub fn error_code(&self) -> Option<&str> {
        match self {
            SlackApiError::SlackErrorCode(raw) => Some(base_slack_error_code(raw)),
            _ => None,
        }
    }

    /// Return the sanitized diagnostic detail attached to a [`SlackApiError::SlackErrorCode`],
    /// if Slack included `detail` or `response_metadata.messages`.
    pub fn error_detail(&self) -> Option<&str> {
        let SlackApiError::SlackErrorCode(raw) = self else {
            return None;
        };
        let (_, tail) = raw.split_once(SLACK_ERROR_DETAIL_MARKER)?;
        let inner = tail.strip_suffix(')').unwrap_or(tail).trim();
        (!inner.is_empty()).then_some(inner)
    }

    /// Whether this error indicates invalid/revoked credentials that should NOT be retried.
    pub fn is_fatal_auth(&self) -> bool {
        matches!(
            self.error_code(),
            Some(
                "invalid_auth"
                    | "not_allowed_token_type"
                    | "account_inactive"
                    | "token_revoked"
                    | "token_expired"
                    | "not_authed"
            )
        )
    }

    /// Whether this error indicates the Slack App is missing an OAuth scope
    /// (e.g. `files:write`, `files:read`, `canvases:write`) and needs Reinstall App.
    pub fn is_missing_scope(&self) -> bool {
        matches!(
            self.error_code(),
            Some("missing_scope" | "not_allowed_token_type")
        )
    }

    /// Whether this error indicates standalone Slack Canvases are unavailable on the
    /// workspace plan or token scopes (triggers seamless fallback to `.md` file upload).
    pub fn is_canvas_unavailable(&self) -> bool {
        matches!(
            self.error_code(),
            Some(
                "free_teams_cannot_create_standalone_canvases"
                    | "missing_scope"
                    | "paid_only"
                    | "plan_upgrade_required"
                    | "feature_not_enabled"
                    | "not_allowed_token_type"
            )
        )
    }

    /// Whether a failed `canvases.create` call should gracefully fall back to
    /// uploading the original document as a regular Slack file (`files.uploadV2`).
    ///
    /// Covers both plan/scope unavailability (`is_canvas_unavailable()`) and Slack
    /// Canvas parser/creation/content rejections (`canvas_creation_failed`,
    /// `canvas_editing_failed`, `canvas_content_too_large`, `invalid_arguments`,
    /// `internal_error`, malformed decode payloads, etc.) while keeping fatal auth
    /// errors, HTTP 429 rate limits (defer/retry), and network transport errors distinct.
    pub fn should_fallback_canvas_to_file(&self) -> bool {
        match self {
            SlackApiError::SlackErrorCode(_) => !self.is_fatal_auth(),
            SlackApiError::Decode(_) => true,
            SlackApiError::RateLimited { .. } | SlackApiError::Transport(_) => false,
        }
    }
}

impl fmt::Display for SlackApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SlackApiError::SlackErrorCode(code) => write!(f, "Slack API error: {code}"),
            SlackApiError::RateLimited { retry_after_secs } => {
                write!(
                    f,
                    "Slack API rate limited (retry after {retry_after_secs}s)"
                )
            }
            SlackApiError::Transport(msg) => write!(f, "Slack HTTP transport error: {msg}"),
            SlackApiError::Decode(msg) => write!(f, "Slack API decode error: {msg}"),
        }
    }
}

impl std::error::Error for SlackApiError {}

/// Synchronous Slack Web API trait (mockable in tests).
/// One suggested prompt chip displayed at the top of an `agent_view` DM (`assistant.threads.setSuggestedPrompts`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SuggestedPrompt {
    pub title: String,
    pub message: String,
}

/// Request payload for Slack's native streaming reply API (`chat.startStream`).
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct StartStreamRequest {
    pub channel: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread_ts: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recipient_user_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recipient_team_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub markdown_text: Option<String>,
}

/// Response returned by `chat.startStream`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartStreamResponse {
    pub channel: String,
    pub ts: String,
}

/// Request payload for `chat.appendStream`.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct AppendStreamRequest {
    pub channel: String,
    pub ts: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub markdown_text: Option<String>,
}

/// Request payload for `chat.stopStream`.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct StopStreamRequest {
    pub channel: String,
    pub ts: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub markdown_text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blocks: Option<Vec<Value>>,
}

pub trait SlackApi: Send + Sync {
    fn auth_test(&self, bot_token: &str) -> Result<AuthTestResponse, SlackApiError>;
    fn apps_connections_open(
        &self,
        app_token: &str,
    ) -> Result<ConnectionsOpenResponse, SlackApiError>;
    fn conversations_open(
        &self,
        bot_token: &str,
        user_id: &str,
    ) -> Result<ConversationOpenResponse, SlackApiError>;
    fn users_info(&self, bot_token: &str, user_id: &str)
        -> Result<UserInfoResponse, SlackApiError>;
    fn users_list(
        &self,
        _bot_token: &str,
        _cursor: Option<&str>,
    ) -> Result<UsersListResponse, SlackApiError> {
        Err(SlackApiError::SlackErrorCode("unimplemented".into()))
    }
    /// Query live presence (`active` | `away`) for a workspace user (`users.getPresence`,
    /// form-urlencoded + Bearer).
    fn users_get_presence(
        &self,
        _bot_token: &str,
        _user_id: &str,
    ) -> Result<PresenceResponse, SlackApiError> {
        Err(SlackApiError::SlackErrorCode("unimplemented".into()))
    }
    fn conversations_list(
        &self,
        _bot_token: &str,
        _cursor: Option<&str>,
    ) -> Result<ConversationsListResponse, SlackApiError> {
        Err(SlackApiError::SlackErrorCode("unimplemented".into()))
    }
    fn conversations_info(
        &self,
        _bot_token: &str,
        _channel_id: &str,
    ) -> Result<ConversationInfoResponse, SlackApiError> {
        Err(SlackApiError::SlackErrorCode("unimplemented".into()))
    }
    fn conversations_members(
        &self,
        _bot_token: &str,
        _channel_id: &str,
        _cursor: Option<&str>,
    ) -> Result<ConversationsMembersResponse, SlackApiError> {
        Ok(ConversationsMembersResponse::default())
    }
    fn conversations_replies(
        &self,
        _bot_token: &str,
        _channel_id: &str,
        _thread_ts: &str,
        _limit: usize,
    ) -> Result<Vec<ThreadMessage>, SlackApiError> {
        Err(SlackApiError::SlackErrorCode("unimplemented".into()))
    }
    /// Fetch thread replies optionally bounded by `oldest` (Slack epoch ts string) and
    /// paginated across long-lived threads, returning up to the latest `limit` messages.
    fn conversations_replies_since(
        &self,
        bot_token: &str,
        channel_id: &str,
        thread_ts: &str,
        limit: usize,
        _oldest: Option<&str>,
    ) -> Result<Vec<ThreadMessage>, SlackApiError> {
        self.conversations_replies(bot_token, channel_id, thread_ts, limit)
    }
    /// Fetch one page of channel/group message history via `conversations.history`.
    /// Default returns an empty page so existing test mocks remain source-compatible.
    #[allow(clippy::too_many_arguments)]
    fn conversations_history(
        &self,
        _bot_token: &str,
        _channel_id: &str,
        _limit: usize,
        _oldest: Option<&str>,
        _latest: Option<&str>,
        _cursor: Option<&str>,
    ) -> Result<SlackHistoryPage, SlackApiError> {
        Ok(SlackHistoryPage::default())
    }
    /// Fetch one exact Slack message by timestamp via `conversations.history`
    /// (`oldest=ts&latest=ts&inclusive=true&limit=1`).
    /// Default delegates to `conversations_history` and matches `m.ts == message_ts`
    /// so existing test mocks remain source-compatible.
    fn conversations_fetch_message(
        &self,
        bot_token: &str,
        channel_id: &str,
        message_ts: &str,
    ) -> Result<Option<SlackReplyMessage>, SlackApiError> {
        let ts = message_ts.trim();
        if ts.is_empty() {
            return Ok(None);
        }
        let page =
            self.conversations_history(bot_token, channel_id, 1, Some(ts), Some(ts), None)?;
        Ok(page.messages.into_iter().find(|m| m.ts == ts))
    }
    /// Fetch one rich paginated page of thread replies via `conversations.replies`.
    #[allow(clippy::too_many_arguments)]
    fn conversations_replies_page(
        &self,
        bot_token: &str,
        channel_id: &str,
        thread_ts: &str,
        limit: usize,
        oldest: Option<&str>,
        _latest: Option<&str>,
        _cursor: Option<&str>,
    ) -> Result<SlackHistoryPage, SlackApiError> {
        let msgs = self
            .conversations_replies_since(bot_token, channel_id, thread_ts, limit, oldest)?
            .into_iter()
            .map(|m| SlackReplyMessage {
                ts: m.ts,
                thread_ts: Some(thread_ts.to_string()),
                user_id: m.user_id,
                bot_id: m.bot_id,
                subtype: None,
                text: m.text,
                files: Vec::new(),
                attachments_summary: Vec::new(),
            })
            .collect();
        Ok(SlackHistoryPage {
            messages: msgs,
            has_more: false,
            next_cursor: None,
        })
    }
    fn chat_post_message(
        &self,
        bot_token: &str,
        req: &PostMessageRequest,
    ) -> Result<PostMessageResponse, SlackApiError>;
    fn chat_update(&self, bot_token: &str, req: &UpdateMessageRequest)
        -> Result<(), SlackApiError>;
    /// Delete a temporary Slack placeholder message (`chat.delete`, JSON Bearer;
    /// `message_not_found` -> `Ok(())`).
    fn chat_delete(
        &self,
        _bot_token: &str,
        _channel: &str,
        _ts: &str,
    ) -> Result<(), SlackApiError> {
        Ok(())
    }
    /// Retrieve a permalink URL for a specific message (`chat.getPermalink`, GET + Bearer).
    /// Default returns `unimplemented` so existing test mocks remain source-compatible.
    fn chat_get_permalink(
        &self,
        _bot_token: &str,
        _channel_id: &str,
        _message_ts: &str,
    ) -> Result<String, SlackApiError> {
        Err(SlackApiError::SlackErrorCode("unimplemented".into()))
    }
    fn views_open(
        &self,
        bot_token: &str,
        trigger_id: &str,
        view: &Value,
    ) -> Result<(), SlackApiError>;
    /// Publish a per-user Slack App Home view (`views.publish`, JSON Bearer).
    /// Default returns `Ok(())` so existing test mocks remain source-compatible.
    fn views_publish(
        &self,
        _bot_token: &str,
        _user_id: &str,
        _view: &Value,
    ) -> Result<(), SlackApiError> {
        Ok(())
    }
    /// Attach an emoji reaction (`reactions.add`, JSON Bearer; `already_reacted` -> `Ok(())`).
    fn reactions_add(
        &self,
        _bot_token: &str,
        _channel: &str,
        _timestamp: &str,
        _name: &str,
    ) -> Result<(), SlackApiError> {
        Ok(())
    }
    /// Remove an emoji reaction (`reactions.remove`, JSON Bearer; `no_reaction` -> `Ok(())`).
    fn reactions_remove(
        &self,
        _bot_token: &str,
        _channel: &str,
        _timestamp: &str,
        _name: &str,
    ) -> Result<(), SlackApiError> {
        Ok(())
    }
    /// Update or clear (`status == ""`) the Slack Assistant thread status indicator
    /// (`assistant.threads.setStatus`, JSON Bearer).
    fn assistant_threads_set_status(
        &self,
        _bot_token: &str,
        _channel_id: &str,
        _thread_ts: &str,
        _status: &str,
    ) -> Result<(), SlackApiError> {
        Ok(())
    }
    /// Update Slack's native Agent/Assistant loading indicator with optional rotating
    /// `loading_messages` (1..=10 items). Clearing (`status == ""`) omits `loading_messages`.
    fn assistant_threads_set_status_with_loading(
        &self,
        bot_token: &str,
        channel_id: &str,
        thread_ts: &str,
        status: &str,
        _loading_messages: &[String],
    ) -> Result<(), SlackApiError> {
        self.assistant_threads_set_status(bot_token, channel_id, thread_ts, status)
    }
    /// Update a modern Agentic App session lifecycle state via `agents.sessions.setStatus`
    /// (`status`: `"active" | "processing" | "suspended" | "closed"`, requires `chat:write`).
    fn agents_sessions_set_status(
        &self,
        _bot_token: &str,
        _channel_id: &str,
        _thread_ts: Option<&str>,
        _status: &str,
    ) -> Result<(), SlackApiError> {
        Ok(())
    }
    /// Set up to 4 quick-action prompt chips via `assistant.threads.setSuggestedPrompts`.
    /// Note: in modern `agent_view`, `thread_ts` MUST be `None` (passing it silently drops the call).
    fn assistant_threads_set_suggested_prompts(
        &self,
        _bot_token: &str,
        _channel_id: &str,
        _thread_ts: Option<&str>,
        _title: Option<&str>,
        _prompts: &[SuggestedPrompt],
    ) -> Result<(), SlackApiError> {
        Ok(())
    }
    /// Start a native Slack streaming reply (`chat.startStream`).
    fn chat_start_stream(
        &self,
        _bot_token: &str,
        _req: &StartStreamRequest,
    ) -> Result<StartStreamResponse, SlackApiError> {
        Err(SlackApiError::SlackErrorCode("unimplemented".into()))
    }
    /// Append markdown text to an open Slack streaming reply (`chat.appendStream`).
    fn chat_append_stream(
        &self,
        _bot_token: &str,
        _req: &AppendStreamRequest,
    ) -> Result<(), SlackApiError> {
        Err(SlackApiError::SlackErrorCode("unimplemented".into()))
    }
    /// Finalize an open Slack streaming reply (`chat.stopStream`), optionally attaching final Block Kit blocks.
    fn chat_stop_stream(
        &self,
        _bot_token: &str,
        _req: &StopStreamRequest,
    ) -> Result<(), SlackApiError> {
        Err(SlackApiError::SlackErrorCode("unimplemented".into()))
    }
    /// Step 1 of modern Slack file upload (`files.getUploadURLExternal`, form-urlencoded + Bearer).
    fn files_get_upload_url_external(
        &self,
        _bot_token: &str,
        _filename: &str,
        _length: usize,
        _snippet_type: Option<&str>,
    ) -> Result<UploadUrlResponse, SlackApiError> {
        Err(SlackApiError::SlackErrorCode("unimplemented".into()))
    }
    /// Step 2 of modern Slack file upload: raw POST to presigned `upload_url` with ZERO
    /// `Authorization` header, `redirects(0)`, and strict host allowlist validation.
    fn upload_bytes_to_external_url(
        &self,
        _upload_url: &str,
        _bytes: &[u8],
    ) -> Result<(), SlackApiError> {
        Err(SlackApiError::SlackErrorCode("unimplemented".into()))
    }
    /// Step 3 of modern Slack file upload (`files.completeUploadExternal`, JSON Bearer).
    fn files_complete_upload_external(
        &self,
        _bot_token: &str,
        _req: &CompleteUploadRequest,
    ) -> Result<CompleteUploadResponse, SlackApiError> {
        Err(SlackApiError::SlackErrorCode("unimplemented".into()))
    }
    /// Securely download a private Slack file attachment using `Authorization: Bearer`
    /// after verifying the strict Slack host allowlist, with `redirects(0)` and a hard
    /// streaming cap of `max_bytes`.
    fn download_private_file(
        &self,
        _bot_token: &str,
        _url: &str,
        _max_bytes: usize,
    ) -> Result<Vec<u8>, SlackApiError> {
        Err(SlackApiError::SlackErrorCode("unimplemented".into()))
    }
    /// Create a standalone Slack Canvas (`canvases.create`, JSON Bearer).
    fn canvases_create(
        &self,
        _bot_token: &str,
        _title: &str,
        _markdown: &str,
    ) -> Result<CanvasCreateResponse, SlackApiError> {
        Err(SlackApiError::SlackErrorCode("unimplemented".into()))
    }
    /// Grant channel access to a Slack Canvas (`canvases.access.set` with `channel_ids`, JSON Bearer).
    fn canvases_access_set(
        &self,
        _bot_token: &str,
        _canvas_id: &str,
        _channel_ids: &[String],
        _access_level: &str,
    ) -> Result<(), SlackApiError> {
        Err(SlackApiError::SlackErrorCode("unimplemented".into()))
    }
    /// Grant per-user access to a Slack Canvas (`canvases.access.set` with `user_ids`, JSON Bearer).
    /// Required for DM (`D...`) deliveries because Slack rejects `D...` IDs in `channel_ids`
    /// with `invalid_arguments` and expects `user_ids` instead.
    fn canvases_access_set_users(
        &self,
        _bot_token: &str,
        _canvas_id: &str,
        _user_ids: &[String],
        _access_level: &str,
    ) -> Result<(), SlackApiError> {
        Err(SlackApiError::SlackErrorCode("unimplemented".into()))
    }
}

/// Real HTTP implementation backed by `ureq`.
#[derive(Clone)]
pub struct HttpSlackApi {
    base_url: String,
    agent: ureq::Agent,
}

impl fmt::Debug for HttpSlackApi {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HttpSlackApi")
            .field("base_url", &self.base_url)
            .finish()
    }
}

impl Default for HttpSlackApi {
    fn default() -> Self {
        Self::new(DEFAULT_API_BASE)
    }
}

impl HttpSlackApi {
    pub fn new(base_url: impl Into<String>) -> Self {
        Self::with_timeouts(
            base_url,
            Duration::from_secs(10),
            Duration::from_secs(15),
            Duration::from_secs(15),
        )
    }

    fn with_timeouts(
        base_url: impl Into<String>,
        timeout_connect: Duration,
        timeout_read: Duration,
        timeout_write: Duration,
    ) -> Self {
        let base_url = base_url.into().trim_end_matches('/').to_string();
        // IMPORTANT:
        // 1. `ureq 2.x` wipes `SO_RCVTIMEO`/`SO_SNDTIMEO` to `None` inside `Stream::reset()`
        //    when returning keep-alive sockets to its pool and never re-applies
        //    `timeout_read`/`timeout_write` on reuse — causing half-open sockets after macOS
        //    sleep or Wi-Fi switches to block forever in `SSLRead`/`__recvfrom`. Disabling
        //    idle connection pooling (`max_idle_connections(0)`) ensures every request opens
        //    a fresh socket with bounded `SO_RCVTIMEO`/`SO_SNDTIMEO`.
        // 2. Avoid `AgentBuilder::timeout(...)` on macOS: `ureq 2.x`'s `DeadlineStream` calls
        //    `setsockopt(SO_RCVTIMEO)` before every header read, which returns `EINVAL`
        //    (`os error 22`) on macOS when the peer closes a `Connection: close` socket fast.
        let mut builder = ureq::AgentBuilder::new()
            .timeout_connect(timeout_connect)
            .timeout_read(timeout_read)
            .timeout_write(timeout_write)
            .max_idle_connections(0)
            .max_idle_connections_per_host(0)
            .redirects(0);
        // `ureq 2.x` never auto-enables `native-tls`: it must be attached
        // explicitly or every `https://` request fails with "no TLS backend".
        if let Ok(tls) = native_tls::TlsConnector::new() {
            builder = builder.tls_connector(Arc::new(tls));
        }
        let agent = builder.build();
        Self { base_url, agent }
    }

    /// Construct using `CC_MOSS_SLACK_API_BASE` in debug builds, else `https://slack.com/api`.
    pub fn from_env() -> Self {
        #[cfg(debug_assertions)]
        if let Ok(url) = std::env::var(TEST_API_BASE_ENV) {
            let trimmed = url.trim();
            if !trimmed.is_empty() {
                return Self::new(trimmed);
            }
        }
        Self::default()
    }

    fn endpoint(&self, method: &str) -> String {
        format!("{}/{method}", self.base_url)
    }

    /// POST with `Content-Type: application/x-www-form-urlencoded` and return both the
    /// parsed JSON payload and normalized `X-OAuth-Scopes` header entries.
    ///
    /// Automatically retries idempotent read endpoints on transient HTTP 429 when
    /// `Retry-After <= MAX_429_RETRY_AFTER_SECS` (up to `MAX_429_READ_RETRIES` times).
    fn post_form_with_scopes(
        &self,
        method: &str,
        token: &str,
        params: &[(&str, &str)],
    ) -> Result<(Value, Vec<String>), SlackApiError> {
        let mut encoded = String::new();
        for (i, (k, v)) in params.iter().enumerate() {
            if i > 0 {
                encoded.push('&');
            }
            encoded.push_str(&percent_encode(k));
            encoded.push('=');
            encoded.push_str(&percent_encode(v));
        }
        let max_attempts = if is_idempotent_read_method(method) {
            1 + MAX_429_READ_RETRIES
        } else {
            1
        };
        let url = self.endpoint(method);
        let auth = format!("Bearer {token}");
        for attempt in 0..max_attempts {
            let resp = self
                .agent
                .post(&url)
                .set("Authorization", &auth)
                .set("Content-Type", "application/x-www-form-urlencoded")
                .send_string(&encoded);
            match parse_response_with_scopes(resp) {
                Err(SlackApiError::RateLimited { retry_after_secs })
                    if attempt + 1 < max_attempts
                        && retry_after_secs <= MAX_429_RETRY_AFTER_SECS =>
                {
                    if retry_after_secs > 0 {
                        std::thread::sleep(Duration::from_secs(retry_after_secs));
                    }
                    continue;
                }
                other => return other,
            }
        }
        unreachable!("max_attempts is always >= 1")
    }

    /// POST with `Content-Type: application/x-www-form-urlencoded` (MANDATORY for
    /// `auth.test`, `apps.connections.open`, `conversations.open`, `users.info`,
    /// `users.list`, `conversations.list`, `conversations.info`, `conversations.replies`).
    fn post_form(
        &self,
        method: &str,
        token: &str,
        params: &[(&str, &str)],
    ) -> Result<Value, SlackApiError> {
        self.post_form_with_scopes(method, token, params)
            .map(|(val, _)| val)
    }

    /// GET with URL-encoded query parameters + `Authorization: Bearer` (e.g. `chat.getPermalink`).
    ///
    /// Automatically retries idempotent GET read endpoints on transient HTTP 429 when
    /// `Retry-After <= MAX_429_RETRY_AFTER_SECS`.
    fn get_query(
        &self,
        method: &str,
        token: &str,
        params: &[(&str, &str)],
    ) -> Result<Value, SlackApiError> {
        let mut url = self.endpoint(method);
        if !params.is_empty() {
            url.push('?');
            for (i, (k, v)) in params.iter().enumerate() {
                if i > 0 {
                    url.push('&');
                }
                url.push_str(&percent_encode(k));
                url.push('=');
                url.push_str(&percent_encode(v));
            }
        }
        let max_attempts = if is_idempotent_read_method(method) {
            1 + MAX_429_READ_RETRIES
        } else {
            1
        };
        let auth = format!("Bearer {token}");
        for attempt in 0..max_attempts {
            let resp = self.agent.get(&url).set("Authorization", &auth).call();
            match parse_response(resp) {
                Err(SlackApiError::RateLimited { retry_after_secs })
                    if attempt + 1 < max_attempts
                        && retry_after_secs <= MAX_429_RETRY_AFTER_SECS =>
                {
                    if retry_after_secs > 0 {
                        std::thread::sleep(Duration::from_secs(retry_after_secs));
                    }
                    continue;
                }
                other => return other,
            }
        }
        unreachable!("max_attempts is always >= 1")
    }

    /// POST with `Content-Type: application/json; charset=utf-8` (for `chat.*`, `views.open`).
    fn post_json(&self, method: &str, token: &str, body: &Value) -> Result<Value, SlackApiError> {
        let payload = serde_json::to_string(body)
            .map_err(|e| SlackApiError::Decode(format!("serialize request: {e}")))?;
        let resp = self
            .agent
            .post(&self.endpoint(method))
            .set("Authorization", &format!("Bearer {token}"))
            .set("Content-Type", "application/json; charset=utf-8")
            .send_string(&payload);
        parse_response(resp)
    }
}

fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for b in input.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn parse_oauth_scopes_header(response: &ureq::Response) -> Vec<String> {
    let mut scopes = Vec::new();
    for raw in response.all("x-oauth-scopes") {
        for token in raw.split(',') {
            let scope = token.trim().to_ascii_lowercase();
            if !scope.is_empty() && !scopes.contains(&scope) {
                scopes.push(scope);
            }
        }
    }
    scopes
}

fn parse_response_with_scopes(
    resp: Result<ureq::Response, ureq::Error>,
) -> Result<(Value, Vec<String>), SlackApiError> {
    let response = match resp {
        Ok(r) => r,
        Err(ureq::Error::Status(429, r)) => {
            let retry_after = r
                .header("Retry-After")
                .and_then(|v| v.trim().parse::<u64>().ok())
                .unwrap_or(5);
            return Err(SlackApiError::RateLimited {
                retry_after_secs: retry_after,
            });
        }
        Err(ureq::Error::Status(code, r)) => {
            let body = r.into_string().unwrap_or_default();
            return Err(SlackApiError::Transport(redact_text(&format!(
                "HTTP {code}: {}",
                body.chars().take(200).collect::<String>()
            ))));
        }
        Err(ureq::Error::Transport(t)) => {
            return Err(SlackApiError::Transport(redact_text(&t.to_string())));
        }
    };
    let oauth_scopes = parse_oauth_scopes_header(&response);
    let text = response
        .into_string()
        .map_err(|e| SlackApiError::Transport(redact_text(&e.to_string())))?;
    let val: Value = serde_json::from_str(&text)
        .map_err(|e| SlackApiError::Decode(format!("invalid JSON from Slack: {e}")))?;
    if val.get("ok").and_then(Value::as_bool) != Some(true) {
        let err = redact_text(
            val.get("error")
                .and_then(Value::as_str)
                .unwrap_or("unknown_error")
                .trim(),
        );
        let code = if err.is_empty() {
            "unknown_error".to_string()
        } else {
            err
        };
        let mut details: Vec<String> = Vec::new();
        if let Some(d) = val
            .get("detail")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            details.push(d.to_string());
        }
        if let Some(msgs) = val
            .get("response_metadata")
            .and_then(|m| m.get("messages"))
            .and_then(Value::as_array)
        {
            for msg in msgs.iter().filter_map(Value::as_str) {
                let trimmed = msg.trim();
                if !trimmed.is_empty() && !details.iter().any(|d| d == trimmed) {
                    details.push(trimmed.to_string());
                }
            }
        }
        if details.is_empty() {
            return Err(SlackApiError::SlackErrorCode(code));
        }
        let redacted = redact_text(&details.join("; "));
        let collapsed: String = redacted
            .chars()
            .map(|c| if c.is_ascii_control() { ' ' } else { c })
            .collect::<String>()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let clipped = clip_error_detail(&collapsed, 300);
        if clipped.is_empty() {
            return Err(SlackApiError::SlackErrorCode(code));
        }
        return Err(SlackApiError::SlackErrorCode(format!(
            "{code}{SLACK_ERROR_DETAIL_MARKER}{clipped})"
        )));
    }
    Ok((val, oauth_scopes))
}

fn clip_error_detail(raw: &str, max_chars: usize) -> String {
    if raw.chars().count() <= max_chars {
        return raw.to_string();
    }
    let keep = max_chars.saturating_sub(1);
    let end = raw
        .char_indices()
        .nth(keep)
        .map_or(raw.len(), |(idx, _)| idx);
    format!("{}…", raw[..end].trim_end())
}

fn parse_response(resp: Result<ureq::Response, ureq::Error>) -> Result<Value, SlackApiError> {
    parse_response_with_scopes(resp).map(|(val, _)| val)
}

fn clean_opt(v: Option<&str>) -> Option<String> {
    v.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn parse_next_cursor(v: &Value) -> Option<String> {
    clean_opt(
        v.get("response_metadata")
            .and_then(|m| m.get("next_cursor"))
            .and_then(Value::as_str),
    )
}

fn parse_workspace_user(user: &Value) -> Option<WorkspaceUser> {
    let id = clean_opt(user.get("id").and_then(Value::as_str))?;
    let profile = user.get("profile");
    let username = clean_opt(user.get("name").and_then(Value::as_str));
    let real_name = clean_opt(
        profile
            .and_then(|p| p.get("real_name"))
            .and_then(Value::as_str)
            .or_else(|| user.get("real_name").and_then(Value::as_str)),
    );
    let display_name = clean_opt(
        profile
            .and_then(|p| p.get("display_name"))
            .and_then(Value::as_str),
    )
    .or_else(|| real_name.clone());
    let title = clean_opt(profile.and_then(|p| p.get("title")).and_then(Value::as_str));
    let timezone = clean_opt(user.get("tz").and_then(Value::as_str));
    let tz_offset = user
        .get("tz_offset")
        .and_then(Value::as_i64)
        .and_then(|v| i32::try_from(v).ok());
    let status_emoji = clean_opt(
        profile
            .and_then(|p| p.get("status_emoji"))
            .and_then(Value::as_str),
    );
    let status_text = clean_opt(
        profile
            .and_then(|p| p.get("status_text"))
            .and_then(Value::as_str),
    );
    let avatar_url = profile.and_then(|p| {
        ["image_192", "image_72", "image_512"]
            .into_iter()
            .find_map(|key| clean_opt(p.get(key).and_then(Value::as_str)))
    });
    let is_bot = user.get("is_bot").and_then(Value::as_bool).unwrap_or(false)
        || user
            .get("is_app_user")
            .and_then(Value::as_bool)
            .unwrap_or(false);
    let deleted = user
        .get("deleted")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    Some(WorkspaceUser {
        id,
        username,
        display_name,
        real_name,
        title,
        timezone,
        tz_offset,
        status_emoji,
        status_text,
        avatar_url,
        is_bot,
        deleted,
    })
}

fn parse_channel_summary(ch: &Value) -> Option<ChannelSummary> {
    let id = clean_opt(ch.get("id").and_then(Value::as_str))?;
    let name = clean_opt(ch.get("name").and_then(Value::as_str)).unwrap_or_else(|| id.clone());
    let topic = clean_opt(
        ch.get("topic")
            .and_then(|t| t.get("value"))
            .and_then(Value::as_str),
    );
    let purpose = clean_opt(
        ch.get("purpose")
            .and_then(|p| p.get("value"))
            .and_then(Value::as_str),
    );
    let is_private = ch
        .get("is_private")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let is_member = ch.get("is_member").and_then(Value::as_bool);
    let num_members = ch.get("num_members").and_then(Value::as_u64);
    Some(ChannelSummary {
        id,
        name,
        topic,
        purpose,
        is_private,
        is_member,
        num_members,
    })
}

fn ts_sort_key(ts: &str) -> (u64, u64) {
    match ts.split_once('.') {
        Some((sec, frac)) => (sec.parse().unwrap_or(0), frac.parse().unwrap_or(0)),
        None => (ts.parse().unwrap_or(0), 0),
    }
}

fn parse_thread_messages(v: &Value) -> Result<Vec<ThreadMessage>, SlackApiError> {
    Ok(v.get("messages")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            SlackApiError::Decode("conversations.replies missing messages array".into())
        })?
        .iter()
        .filter_map(|m| {
            let ts = clean_opt(m.get("ts").and_then(Value::as_str))?;
            let user_id = clean_opt(m.get("user").and_then(Value::as_str));
            let bot_id = clean_opt(m.get("bot_id").and_then(Value::as_str));
            let text = m
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            Some(ThreadMessage {
                ts,
                user_id,
                bot_id,
                text,
            })
        })
        .collect())
}

fn parse_history_messages(
    v: &Value,
    endpoint: &str,
) -> Result<Vec<SlackReplyMessage>, SlackApiError> {
    Ok(v.get("messages")
        .and_then(Value::as_array)
        .ok_or_else(|| SlackApiError::Decode(format!("{endpoint} missing messages array")))?
        .iter()
        .filter_map(|m| {
            let ts = clean_opt(m.get("ts").and_then(Value::as_str))?;
            let thread_ts = clean_opt(m.get("thread_ts").and_then(Value::as_str));
            let user_id = clean_opt(m.get("user").and_then(Value::as_str));
            let bot_id = clean_opt(m.get("bot_id").and_then(Value::as_str));
            let subtype = clean_opt(m.get("subtype").and_then(Value::as_str));
            let text = m
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let files = m
                .get("files")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|f| {
                            let name = clean_opt(f.get("name").and_then(Value::as_str))
                                .or_else(|| clean_opt(f.get("title").and_then(Value::as_str)))?;
                            let mimetype = clean_opt(f.get("mimetype").and_then(Value::as_str));
                            let size = f.get("size").and_then(Value::as_u64);
                            Some(SlackFileSummary {
                                name,
                                mimetype,
                                size,
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            let attachments_summary = m
                .get("attachments")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|a| {
                            clean_opt(a.get("title").and_then(Value::as_str))
                                .or_else(|| clean_opt(a.get("fallback").and_then(Value::as_str)))
                                .or_else(|| clean_opt(a.get("pretext").and_then(Value::as_str)))
                        })
                        .collect()
                })
                .unwrap_or_default();
            Some(SlackReplyMessage {
                ts,
                thread_ts,
                user_id,
                bot_id,
                subtype,
                text,
                files,
                attachments_summary,
            })
        })
        .collect())
}

impl SlackApi for HttpSlackApi {
    fn auth_test(&self, bot_token: &str) -> Result<AuthTestResponse, SlackApiError> {
        let (v, oauth_scopes) = self.post_form_with_scopes("auth.test", bot_token, &[])?;
        Ok(AuthTestResponse {
            team_id: v
                .get("team_id")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            team: v
                .get("team")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            user_id: v
                .get("user_id")
                .and_then(Value::as_str)
                .ok_or_else(|| SlackApiError::Decode("auth.test missing user_id".into()))?
                .to_string(),
            user: v
                .get("user")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            bot_id: clean_opt(v.get("bot_id").and_then(Value::as_str)),
            oauth_scopes,
        })
    }

    fn apps_connections_open(
        &self,
        app_token: &str,
    ) -> Result<ConnectionsOpenResponse, SlackApiError> {
        let v = self.post_form("apps.connections.open", app_token, &[])?;
        let url = v
            .get("url")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| SlackApiError::Decode("apps.connections.open missing url".into()))?
            .to_string();
        Ok(ConnectionsOpenResponse { url })
    }

    fn conversations_open(
        &self,
        bot_token: &str,
        user_id: &str,
    ) -> Result<ConversationOpenResponse, SlackApiError> {
        let v = self.post_form("conversations.open", bot_token, &[("users", user_id)])?;
        let channel_id = v
            .get("channel")
            .and_then(|c| c.get("id"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| SlackApiError::Decode("conversations.open missing channel.id".into()))?
            .to_string();
        Ok(ConversationOpenResponse { channel_id })
    }

    fn users_info(
        &self,
        bot_token: &str,
        user_id: &str,
    ) -> Result<UserInfoResponse, SlackApiError> {
        let v = self.post_form("users.info", bot_token, &[("user", user_id)])?;
        let user = v
            .get("user")
            .ok_or_else(|| SlackApiError::Decode("users.info missing user object".into()))?;
        let profile = user.get("profile");
        let username = clean_opt(user.get("name").and_then(Value::as_str));
        let real_name = clean_opt(
            profile
                .and_then(|p| p.get("real_name"))
                .and_then(Value::as_str)
                .or_else(|| user.get("real_name").and_then(Value::as_str)),
        );
        let display_name = clean_opt(
            profile
                .and_then(|p| p.get("display_name"))
                .and_then(Value::as_str),
        )
        .or_else(|| real_name.clone());
        let avatar_url = profile.and_then(|p| {
            ["image_192", "image_72", "image_512"]
                .into_iter()
                .find_map(|key| clean_opt(p.get(key).and_then(Value::as_str)))
        });
        let tz = clean_opt(user.get("tz").and_then(Value::as_str));
        let tz_offset = user
            .get("tz_offset")
            .and_then(Value::as_i64)
            .and_then(|v| i32::try_from(v).ok());
        let status_emoji = clean_opt(
            profile
                .and_then(|p| p.get("status_emoji"))
                .and_then(Value::as_str),
        );
        let status_text = clean_opt(
            profile
                .and_then(|p| p.get("status_text"))
                .and_then(Value::as_str),
        );
        Ok(UserInfoResponse {
            id: clean_opt(user.get("id").and_then(Value::as_str))
                .unwrap_or_else(|| user_id.to_string()),
            username,
            display_name,
            real_name,
            avatar_url,
            tz,
            tz_offset,
            status_emoji,
            status_text,
        })
    }

    fn users_list(
        &self,
        bot_token: &str,
        cursor: Option<&str>,
    ) -> Result<UsersListResponse, SlackApiError> {
        let mut params: Vec<(&str, &str)> = vec![("limit", "200")];
        if let Some(c) = cursor.map(str::trim).filter(|s| !s.is_empty()) {
            params.push(("cursor", c));
        }
        let v = self.post_form("users.list", bot_token, &params)?;
        let members = v
            .get("members")
            .and_then(Value::as_array)
            .ok_or_else(|| SlackApiError::Decode("users.list missing members array".into()))?
            .iter()
            .filter_map(parse_workspace_user)
            .collect();
        Ok(UsersListResponse {
            members,
            next_cursor: parse_next_cursor(&v),
        })
    }

    fn users_get_presence(
        &self,
        bot_token: &str,
        user_id: &str,
    ) -> Result<PresenceResponse, SlackApiError> {
        let v = self.post_form("users.getPresence", bot_token, &[("user", user_id)])?;
        let presence = clean_opt(v.get("presence").and_then(Value::as_str))
            .ok_or_else(|| SlackApiError::Decode("users.getPresence missing presence".into()))?;
        let online = v.get("online").and_then(Value::as_bool);
        let auto_away = v.get("auto_away").and_then(Value::as_bool);
        let manual_away = v.get("manual_away").and_then(Value::as_bool);
        Ok(PresenceResponse {
            presence,
            online,
            auto_away,
            manual_away,
        })
    }

    fn conversations_list(
        &self,
        bot_token: &str,
        cursor: Option<&str>,
    ) -> Result<ConversationsListResponse, SlackApiError> {
        let mut params: Vec<(&str, &str)> = vec![
            ("types", "public_channel,private_channel"),
            ("exclude_archived", "true"),
            ("limit", "200"),
        ];
        if let Some(c) = cursor.map(str::trim).filter(|s| !s.is_empty()) {
            params.push(("cursor", c));
        }
        let v = self.post_form("conversations.list", bot_token, &params)?;
        let channels = v
            .get("channels")
            .and_then(Value::as_array)
            .ok_or_else(|| {
                SlackApiError::Decode("conversations.list missing channels array".into())
            })?
            .iter()
            .filter_map(parse_channel_summary)
            .collect();
        Ok(ConversationsListResponse {
            channels,
            next_cursor: parse_next_cursor(&v),
        })
    }

    fn conversations_info(
        &self,
        bot_token: &str,
        channel_id: &str,
    ) -> Result<ConversationInfoResponse, SlackApiError> {
        let v = self.post_form(
            "conversations.info",
            bot_token,
            &[("channel", channel_id), ("include_num_members", "true")],
        )?;
        let ch = v.get("channel").ok_or_else(|| {
            SlackApiError::Decode("conversations.info missing channel object".into())
        })?;
        parse_channel_summary(ch)
            .ok_or_else(|| SlackApiError::Decode("conversations.info channel missing id".into()))
    }

    fn conversations_members(
        &self,
        bot_token: &str,
        channel_id: &str,
        cursor: Option<&str>,
    ) -> Result<ConversationsMembersResponse, SlackApiError> {
        let mut params: Vec<(&str, &str)> = vec![("channel", channel_id), ("limit", "200")];
        if let Some(c) = cursor.map(str::trim).filter(|s| !s.is_empty()) {
            params.push(("cursor", c));
        }
        let v = self.post_form("conversations.members", bot_token, &params)?;
        let members = v
            .get("members")
            .and_then(Value::as_array)
            .ok_or_else(|| {
                SlackApiError::Decode("conversations.members missing members array".into())
            })?
            .iter()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();
        Ok(ConversationsMembersResponse {
            members,
            next_cursor: parse_next_cursor(&v),
        })
    }

    fn conversations_replies(
        &self,
        bot_token: &str,
        channel_id: &str,
        thread_ts: &str,
        limit: usize,
    ) -> Result<Vec<ThreadMessage>, SlackApiError> {
        let clamped = limit.clamp(1, 20);
        let limit_str = clamped.to_string();
        let v = self.post_form(
            "conversations.replies",
            bot_token,
            &[
                ("channel", channel_id),
                ("ts", thread_ts),
                ("limit", &limit_str),
            ],
        )?;
        let mut messages = parse_thread_messages(&v)?;
        messages.sort_by_key(|m| ts_sort_key(&m.ts));
        if messages.len() > clamped {
            messages = messages.split_off(messages.len() - clamped);
        }
        Ok(messages)
    }

    fn conversations_replies_since(
        &self,
        bot_token: &str,
        channel_id: &str,
        thread_ts: &str,
        limit: usize,
        oldest: Option<&str>,
    ) -> Result<Vec<ThreadMessage>, SlackApiError> {
        const MAX_PAGES: usize = 5;
        let clamped = limit.clamp(1, 50);
        let page_limit = clamped.to_string();
        let clean_oldest = oldest.map(str::trim).filter(|s| !s.is_empty());
        let mut seen_ts = std::collections::HashSet::new();
        let mut messages = Vec::new();
        let mut cursor: Option<String> = None;

        for _ in 0..MAX_PAGES {
            let mut params: Vec<(&str, &str)> = vec![
                ("channel", channel_id),
                ("ts", thread_ts),
                ("limit", &page_limit),
            ];
            if let Some(old) = clean_oldest {
                params.push(("oldest", old));
            }
            if let Some(ref c) = cursor {
                params.push(("cursor", c.as_str()));
            }
            let v = self.post_form("conversations.replies", bot_token, &params)?;
            for m in parse_thread_messages(&v)? {
                if seen_ts.insert(m.ts.clone()) {
                    messages.push(m);
                }
            }
            cursor = parse_next_cursor(&v);
            if cursor.is_none() {
                break;
            }
        }
        messages.sort_by_key(|m| ts_sort_key(&m.ts));
        if messages.len() > clamped {
            let root = if messages.first().is_some_and(|m| m.ts == thread_ts) {
                Some(messages.remove(0))
            } else {
                None
            };
            let tail_cap = if root.is_some() {
                clamped.saturating_sub(1)
            } else {
                clamped
            };
            if messages.len() > tail_cap {
                messages = messages.split_off(messages.len() - tail_cap);
            }
            if let Some(r) = root {
                messages.insert(0, r);
            }
        }
        Ok(messages)
    }

    fn conversations_history(
        &self,
        bot_token: &str,
        channel_id: &str,
        limit: usize,
        oldest: Option<&str>,
        latest: Option<&str>,
        cursor: Option<&str>,
    ) -> Result<SlackHistoryPage, SlackApiError> {
        let clamped = limit.clamp(1, 100);
        let limit_str = clamped.to_string();
        let mut params: Vec<(&str, &str)> = vec![
            ("channel", channel_id),
            ("limit", &limit_str),
            ("inclusive", "false"),
        ];
        if let Some(old) = oldest.map(str::trim).filter(|s| !s.is_empty()) {
            params.push(("oldest", old));
        }
        if let Some(lat) = latest.map(str::trim).filter(|s| !s.is_empty()) {
            params.push(("latest", lat));
        }
        if let Some(cur) = cursor.map(str::trim).filter(|s| !s.is_empty()) {
            params.push(("cursor", cur));
        }
        let v = self.post_form("conversations.history", bot_token, &params)?;
        let messages = parse_history_messages(&v, "conversations.history")?;
        let next_cursor = parse_next_cursor(&v);
        let has_more =
            v.get("has_more").and_then(Value::as_bool).unwrap_or(false) || next_cursor.is_some();
        Ok(SlackHistoryPage {
            messages,
            has_more,
            next_cursor,
        })
    }

    fn conversations_fetch_message(
        &self,
        bot_token: &str,
        channel_id: &str,
        message_ts: &str,
    ) -> Result<Option<SlackReplyMessage>, SlackApiError> {
        let ts = message_ts.trim();
        if ts.is_empty() {
            return Ok(None);
        }
        let params: [(&str, &str); 5] = [
            ("channel", channel_id),
            ("oldest", ts),
            ("latest", ts),
            ("inclusive", "true"),
            ("limit", "1"),
        ];
        let v = self.post_form("conversations.history", bot_token, &params)?;
        let messages = parse_history_messages(&v, "conversations.history")?;
        Ok(messages.into_iter().find(|m| m.ts == ts))
    }

    fn conversations_replies_page(
        &self,
        bot_token: &str,
        channel_id: &str,
        thread_ts: &str,
        limit: usize,
        oldest: Option<&str>,
        latest: Option<&str>,
        cursor: Option<&str>,
    ) -> Result<SlackHistoryPage, SlackApiError> {
        let clamped = limit.clamp(1, 100);
        let limit_str = clamped.to_string();
        let mut params: Vec<(&str, &str)> = vec![
            ("channel", channel_id),
            ("ts", thread_ts),
            ("limit", &limit_str),
            ("inclusive", "false"),
        ];
        if let Some(old) = oldest.map(str::trim).filter(|s| !s.is_empty()) {
            params.push(("oldest", old));
        }
        if let Some(lat) = latest.map(str::trim).filter(|s| !s.is_empty()) {
            params.push(("latest", lat));
        }
        if let Some(cur) = cursor.map(str::trim).filter(|s| !s.is_empty()) {
            params.push(("cursor", cur));
        }
        let v = self.post_form("conversations.replies", bot_token, &params)?;
        let messages = parse_history_messages(&v, "conversations.replies")?;
        let next_cursor = parse_next_cursor(&v);
        let has_more =
            v.get("has_more").and_then(Value::as_bool).unwrap_or(false) || next_cursor.is_some();
        Ok(SlackHistoryPage {
            messages,
            has_more,
            next_cursor,
        })
    }

    fn chat_post_message(
        &self,
        bot_token: &str,
        req: &PostMessageRequest,
    ) -> Result<PostMessageResponse, SlackApiError> {
        let mut body = json!({
            "channel": req.channel,
            "text": sanitize_outbound(&req.text),
            "unfurl_links": false,
            "unfurl_media": false,
        });
        if let Some(ts) = req.thread_ts.as_deref().filter(|s| !s.is_empty()) {
            body["thread_ts"] = json!(ts);
        }
        if let Some(blocks) = &req.blocks {
            body["blocks"] = json!(blocks);
        }
        let v = self.post_json("chat.postMessage", bot_token, &body)?;
        Ok(PostMessageResponse {
            channel: v
                .get("channel")
                .and_then(Value::as_str)
                .unwrap_or(&req.channel)
                .to_string(),
            ts: v
                .get("ts")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
        })
    }

    fn chat_update(
        &self,
        bot_token: &str,
        req: &UpdateMessageRequest,
    ) -> Result<(), SlackApiError> {
        let mut body = json!({
            "channel": req.channel,
            "ts": req.ts,
            "text": sanitize_outbound(&req.text),
        });
        if let Some(blocks) = &req.blocks {
            body["blocks"] = json!(blocks);
        }
        self.post_json("chat.update", bot_token, &body)?;
        Ok(())
    }

    fn chat_delete(&self, bot_token: &str, channel: &str, ts: &str) -> Result<(), SlackApiError> {
        let body = json!({
            "channel": channel,
            "ts": ts,
        });
        match self.post_json("chat.delete", bot_token, &body) {
            Ok(_) => Ok(()),
            Err(ref e) if e.error_code() == Some("message_not_found") => Ok(()),
            Err(e) => Err(e),
        }
    }

    fn chat_get_permalink(
        &self,
        bot_token: &str,
        channel_id: &str,
        message_ts: &str,
    ) -> Result<String, SlackApiError> {
        let v = self.get_query(
            "chat.getPermalink",
            bot_token,
            &[("channel", channel_id), ("message_ts", message_ts)],
        )?;
        clean_opt(v.get("permalink").and_then(Value::as_str))
            .ok_or_else(|| SlackApiError::Decode("chat.getPermalink missing permalink".into()))
    }

    fn views_open(
        &self,
        bot_token: &str,
        trigger_id: &str,
        view: &Value,
    ) -> Result<(), SlackApiError> {
        let body = json!({
            "trigger_id": trigger_id,
            "view": view,
        });
        self.post_json("views.open", bot_token, &body)?;
        Ok(())
    }

    fn views_publish(
        &self,
        bot_token: &str,
        user_id: &str,
        view: &Value,
    ) -> Result<(), SlackApiError> {
        let body = json!({
            "user_id": user_id,
            "view": view,
        });
        self.post_json("views.publish", bot_token, &body)?;
        Ok(())
    }

    fn reactions_add(
        &self,
        bot_token: &str,
        channel: &str,
        timestamp: &str,
        name: &str,
    ) -> Result<(), SlackApiError> {
        let body = json!({
            "channel": channel,
            "timestamp": timestamp,
            "name": name,
        });
        match self.post_json("reactions.add", bot_token, &body) {
            Ok(_) => Ok(()),
            Err(ref e) if e.error_code() == Some("already_reacted") => Ok(()),
            Err(e) => Err(e),
        }
    }

    fn reactions_remove(
        &self,
        bot_token: &str,
        channel: &str,
        timestamp: &str,
        name: &str,
    ) -> Result<(), SlackApiError> {
        let body = json!({
            "channel": channel,
            "timestamp": timestamp,
            "name": name,
        });
        match self.post_json("reactions.remove", bot_token, &body) {
            Ok(_) => Ok(()),
            Err(ref e) if e.error_code() == Some("no_reaction") => Ok(()),
            Err(e) => Err(e),
        }
    }

    fn assistant_threads_set_status(
        &self,
        bot_token: &str,
        channel_id: &str,
        thread_ts: &str,
        status: &str,
    ) -> Result<(), SlackApiError> {
        let body = json!({
            "channel_id": channel_id,
            "thread_ts": thread_ts,
            "status": status,
        });
        self.post_json("assistant.threads.setStatus", bot_token, &body)?;
        Ok(())
    }

    fn assistant_threads_set_status_with_loading(
        &self,
        bot_token: &str,
        channel_id: &str,
        thread_ts: &str,
        status: &str,
        loading_messages: &[String],
    ) -> Result<(), SlackApiError> {
        let cleaned_status = sanitize_outbound(status);
        let cleaned_msgs: Vec<String> = loading_messages
            .iter()
            .map(|m| sanitize_outbound(m.trim()))
            .filter(|m| !m.is_empty())
            .take(10)
            .collect();
        if cleaned_status.is_empty() || cleaned_msgs.is_empty() {
            return self.assistant_threads_set_status(
                bot_token,
                channel_id,
                thread_ts,
                &cleaned_status,
            );
        }
        let body = json!({
            "channel_id": channel_id,
            "thread_ts": thread_ts,
            "status": cleaned_status,
            "loading_messages": cleaned_msgs,
        });
        match self.post_json("assistant.threads.setStatus", bot_token, &body) {
            Ok(_) => Ok(()),
            Err(ref e) if e.error_code() == Some("invalid_arguments") => {
                // Backward-compatible fallback for workspaces that reject `loading_messages`.
                self.assistant_threads_set_status(bot_token, channel_id, thread_ts, &cleaned_status)
            }
            Err(e) => Err(e),
        }
    }

    fn agents_sessions_set_status(
        &self,
        bot_token: &str,
        channel_id: &str,
        thread_ts: Option<&str>,
        status: &str,
    ) -> Result<(), SlackApiError> {
        let mut body = json!({
            "channel_id": channel_id,
            "status": status,
        });
        if let Some(ts) = thread_ts.map(str::trim).filter(|s| !s.is_empty()) {
            body["thread_ts"] = json!(ts);
        }
        self.post_json("agents.sessions.setStatus", bot_token, &body)?;
        Ok(())
    }

    fn assistant_threads_set_suggested_prompts(
        &self,
        bot_token: &str,
        channel_id: &str,
        thread_ts: Option<&str>,
        title: Option<&str>,
        prompts: &[SuggestedPrompt],
    ) -> Result<(), SlackApiError> {
        let capped: Vec<&SuggestedPrompt> = prompts.iter().take(4).collect();
        let mut body = json!({
            "channel_id": channel_id,
            "prompts": capped,
        });
        if let Some(ts) = thread_ts.map(str::trim).filter(|s| !s.is_empty()) {
            body["thread_ts"] = json!(ts);
        }
        if let Some(t) = title.map(str::trim).filter(|s| !s.is_empty()) {
            body["title"] = json!(t);
        }
        self.post_json("assistant.threads.setSuggestedPrompts", bot_token, &body)?;
        Ok(())
    }

    fn chat_start_stream(
        &self,
        bot_token: &str,
        req: &StartStreamRequest,
    ) -> Result<StartStreamResponse, SlackApiError> {
        let sanitized = StartStreamRequest {
            channel: req.channel.clone(),
            thread_ts: req.thread_ts.clone(),
            recipient_user_id: req.recipient_user_id.clone(),
            recipient_team_id: req.recipient_team_id.clone(),
            markdown_text: req.markdown_text.as_deref().map(sanitize_outbound),
        };
        let body = serde_json::to_value(&sanitized)
            .map_err(|e| SlackApiError::Decode(format!("encode chat.startStream: {e}")))?;
        let v = self.post_json("chat.startStream", bot_token, &body)?;
        let ts = clean_opt(v.get("ts").and_then(Value::as_str))
            .ok_or_else(|| SlackApiError::Decode("chat.startStream missing ts".into()))?;
        let channel = clean_opt(v.get("channel").and_then(Value::as_str))
            .unwrap_or_else(|| req.channel.clone());
        Ok(StartStreamResponse { channel, ts })
    }

    fn chat_append_stream(
        &self,
        bot_token: &str,
        req: &AppendStreamRequest,
    ) -> Result<(), SlackApiError> {
        let sanitized = AppendStreamRequest {
            channel: req.channel.clone(),
            ts: req.ts.clone(),
            markdown_text: req.markdown_text.as_deref().map(sanitize_outbound),
        };
        let body = serde_json::to_value(&sanitized)
            .map_err(|e| SlackApiError::Decode(format!("encode chat.appendStream: {e}")))?;
        self.post_json("chat.appendStream", bot_token, &body)?;
        Ok(())
    }

    fn chat_stop_stream(
        &self,
        bot_token: &str,
        req: &StopStreamRequest,
    ) -> Result<(), SlackApiError> {
        let sanitized = StopStreamRequest {
            channel: req.channel.clone(),
            ts: req.ts.clone(),
            markdown_text: req.markdown_text.as_deref().map(sanitize_outbound),
            blocks: req.blocks.clone(),
        };
        let body = serde_json::to_value(&sanitized)
            .map_err(|e| SlackApiError::Decode(format!("encode chat.stopStream: {e}")))?;
        self.post_json("chat.stopStream", bot_token, &body)?;
        Ok(())
    }

    fn files_get_upload_url_external(
        &self,
        bot_token: &str,
        filename: &str,
        length: usize,
        snippet_type: Option<&str>,
    ) -> Result<UploadUrlResponse, SlackApiError> {
        let len_str = length.to_string();
        let mut params: Vec<(&str, &str)> = vec![("filename", filename), ("length", &len_str)];
        if let Some(st) = snippet_type.map(str::trim).filter(|s| !s.is_empty()) {
            params.push(("snippet_type", st));
        }
        let v = self.post_form("files.getUploadURLExternal", bot_token, &params)?;
        let upload_url =
            clean_opt(v.get("upload_url").and_then(Value::as_str)).ok_or_else(|| {
                SlackApiError::Decode("files.getUploadURLExternal missing upload_url".into())
            })?;
        let file_id = clean_opt(v.get("file_id").and_then(Value::as_str)).ok_or_else(|| {
            SlackApiError::Decode("files.getUploadURLExternal missing file_id".into())
        })?;
        Ok(UploadUrlResponse {
            upload_url,
            file_id,
        })
    }

    fn upload_bytes_to_external_url(
        &self,
        upload_url: &str,
        bytes: &[u8],
    ) -> Result<(), SlackApiError> {
        if !crate::slack::files::is_allowed_upload_url(upload_url) {
            return Err(SlackApiError::Transport(
                "refusing disallowed external upload URL".into(),
            ));
        }
        let resp = self
            .agent
            .post(upload_url)
            .timeout(Duration::from_secs(60))
            .set("Content-Type", "application/octet-stream")
            .send_bytes(bytes);
        match resp {
            Ok(r) if (200..300).contains(&r.status()) => Ok(()),
            Ok(r) => {
                let status = r.status();
                let body = r.into_string().unwrap_or_default();
                Err(SlackApiError::Transport(redact_text(&format!(
                    "HTTP {status}: {}",
                    body.chars().take(200).collect::<String>()
                ))))
            }
            Err(ureq::Error::Status(429, r)) => {
                let retry_after = r
                    .header("Retry-After")
                    .and_then(|v| v.trim().parse::<u64>().ok())
                    .unwrap_or(5);
                Err(SlackApiError::RateLimited {
                    retry_after_secs: retry_after,
                })
            }
            Err(ureq::Error::Status(code, r)) => {
                let body = r.into_string().unwrap_or_default();
                Err(SlackApiError::Transport(redact_text(&format!(
                    "HTTP {code}: {}",
                    body.chars().take(200).collect::<String>()
                ))))
            }
            Err(ureq::Error::Transport(t)) => {
                Err(SlackApiError::Transport(redact_text(&t.to_string())))
            }
        }
    }

    fn files_complete_upload_external(
        &self,
        bot_token: &str,
        req: &CompleteUploadRequest,
    ) -> Result<CompleteUploadResponse, SlackApiError> {
        let files_json: Vec<Value> = req
            .files
            .iter()
            .map(|f| {
                json!({
                    "id": f.id,
                    "title": sanitize_outbound(&f.title),
                })
            })
            .collect();
        let mut body = json!({
            "files": files_json,
            "channel_id": req.channel_id,
        });
        if let Some(ts) = req
            .thread_ts
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            body["thread_ts"] = json!(ts);
        }
        match &req.comment {
            UploadComment::None => {}
            UploadComment::InitialComment(text) => {
                // Slack `files.completeUploadExternal` parses `initial_comment` as legacy
                // `mrkdwn` (not Block Kit `type: "markdown"`), so convert Markdown syntax
                // (`**bold**`, `- bullets`, bracketed inline `` `code` ``) and sanitize secrets.
                let clean = crate::slack::format::to_legacy_mrkdwn(text);
                if !clean.trim().is_empty() {
                    body["initial_comment"] = json!(clean);
                }
            }
            UploadComment::Blocks(blocks) => {
                if !blocks.is_empty() {
                    body["blocks"] = json!(blocks);
                }
            }
        }
        let v = self.post_json("files.completeUploadExternal", bot_token, &body)?;
        let file_ids = v
            .get("files")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|f| clean_opt(f.get("id").and_then(Value::as_str)))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        Ok(CompleteUploadResponse { file_ids })
    }

    fn download_private_file(
        &self,
        bot_token: &str,
        url: &str,
        max_bytes: usize,
    ) -> Result<Vec<u8>, SlackApiError> {
        if !crate::slack::files::is_allowed_slack_download_url(url) {
            return Err(SlackApiError::Transport(
                "refusing disallowed Slack download URL".into(),
            ));
        }
        let resp = self
            .agent
            .get(url)
            .timeout(Duration::from_secs(30))
            .set("Authorization", &format!("Bearer {bot_token}"))
            .call();
        let response = match resp {
            Ok(r) => r,
            Err(ureq::Error::Status(401 | 403, _)) => {
                return Err(SlackApiError::SlackErrorCode("missing_scope".into()));
            }
            Err(ureq::Error::Status(429, r)) => {
                let retry_after = r
                    .header("Retry-After")
                    .and_then(|v| v.trim().parse::<u64>().ok())
                    .unwrap_or(5);
                return Err(SlackApiError::RateLimited {
                    retry_after_secs: retry_after,
                });
            }
            Err(ureq::Error::Status(code, r)) => {
                let body = r.into_string().unwrap_or_default();
                return Err(SlackApiError::Transport(redact_text(&format!(
                    "HTTP {code}: {}",
                    body.chars().take(200).collect::<String>()
                ))));
            }
            Err(ureq::Error::Transport(t)) => {
                return Err(SlackApiError::Transport(redact_text(&t.to_string())));
            }
        };

        let status = response.status();
        // `redirects(0)` returns 3xx as `Ok(Response)`. Slack redirects missing `files:read`
        // downloads to a login page; never follow redirects and never leak the Bearer token.
        if (300..400).contains(&status) {
            return Err(SlackApiError::SlackErrorCode("missing_scope".into()));
        }
        if !(200..300).contains(&status) {
            return Err(SlackApiError::Transport(format!("HTTP {status}")));
        }

        let is_html = response
            .header("Content-Type")
            .is_some_and(|ct| ct.to_ascii_lowercase().starts_with("text/html"));
        let is_attachment = response
            .header("Content-Disposition")
            .is_some_and(|cd| cd.to_ascii_lowercase().contains("attachment"));
        if is_html && !is_attachment {
            return Err(SlackApiError::SlackErrorCode("missing_scope".into()));
        }

        if let Some(cl) = response
            .header("Content-Length")
            .and_then(|v| v.trim().parse::<usize>().ok())
        {
            if cl > max_bytes {
                return Err(SlackApiError::SlackErrorCode("file_too_large".into()));
            }
        }

        let mut buf = Vec::new();
        response
            .into_reader()
            .take((max_bytes as u64).saturating_add(1))
            .read_to_end(&mut buf)
            .map_err(|e| SlackApiError::Transport(redact_text(&e.to_string())))?;
        if buf.len() > max_bytes {
            return Err(SlackApiError::SlackErrorCode("file_too_large".into()));
        }
        Ok(buf)
    }

    fn canvases_create(
        &self,
        bot_token: &str,
        title: &str,
        markdown: &str,
    ) -> Result<CanvasCreateResponse, SlackApiError> {
        let body = json!({
            "title": sanitize_outbound(title),
            "document_content": {
                "type": "markdown",
                "markdown": sanitize_outbound(markdown),
            }
        });
        let v = self.post_json("canvases.create", bot_token, &body)?;
        let canvas_id = clean_opt(v.get("canvas_id").and_then(Value::as_str))
            .ok_or_else(|| SlackApiError::Decode("canvases.create missing canvas_id".into()))?;
        let url = clean_opt(
            v.get("url")
                .and_then(Value::as_str)
                .or_else(|| v.get("canvas_url").and_then(Value::as_str)),
        );
        Ok(CanvasCreateResponse { canvas_id, url })
    }

    fn canvases_access_set(
        &self,
        bot_token: &str,
        canvas_id: &str,
        channel_ids: &[String],
        access_level: &str,
    ) -> Result<(), SlackApiError> {
        let body = json!({
            "canvas_id": canvas_id,
            "access_level": access_level,
            "channel_ids": channel_ids,
        });
        self.post_json("canvases.access.set", bot_token, &body)?;
        Ok(())
    }

    fn canvases_access_set_users(
        &self,
        bot_token: &str,
        canvas_id: &str,
        user_ids: &[String],
        access_level: &str,
    ) -> Result<(), SlackApiError> {
        let body = json!({
            "canvas_id": canvas_id,
            "access_level": access_level,
            "user_ids": user_ids,
        });
        self.post_json("canvases.access.set", bot_token, &body)?;
        Ok(())
    }
}

/// Download a Slack bot avatar from an allowlisted public CDN URL without sending
/// any `Authorization` header, without following redirects, capped at `max_bytes`,
/// and validated for both MIME type (`image/png`, `image/jpeg`, `image/webp`) and
/// magic header bytes. Returns `(bytes, extension)`.
pub fn download_avatar_bytes(
    url: &str,
    max_bytes: usize,
) -> Result<(Vec<u8>, &'static str), SlackApiError> {
    if !crate::slack::files::is_allowed_avatar_url(url) {
        return Err(SlackApiError::Transport(
            "refusing disallowed Slack avatar URL".into(),
        ));
    }
    let cap = max_bytes.clamp(1, BOT_AVATAR_MAX_BYTES);
    let mut builder = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(5))
        .timeout_read(Duration::from_secs(10))
        .timeout_write(Duration::from_secs(10))
        .max_idle_connections(0)
        .max_idle_connections_per_host(0)
        .redirects(0);
    if let Ok(tls) = native_tls::TlsConnector::new() {
        builder = builder.tls_connector(Arc::new(tls));
    }
    let agent = builder.build();
    let response = match agent.get(url).call() {
        Ok(r) => r,
        Err(ureq::Error::Status(code, _)) => {
            return Err(SlackApiError::Transport(format!("avatar HTTP {code}")));
        }
        Err(ureq::Error::Transport(t)) => {
            return Err(SlackApiError::Transport(redact_text(&t.to_string())));
        }
    };
    let status = response.status();
    if !(200..300).contains(&status) {
        return Err(SlackApiError::Transport(format!("avatar HTTP {status}")));
    }
    let has_content_type = response.header("Content-Type").is_some();
    let header_ext = response
        .header("Content-Type")
        .and_then(|ct| ct.split(';').next())
        .map(|s| s.trim().to_ascii_lowercase())
        .and_then(|mime| match mime.as_str() {
            "image/png" => Some("png"),
            "image/jpeg" | "image/jpg" => Some("jpg"),
            "image/webp" => Some("webp"),
            _ => None,
        });
    let mut buf = Vec::new();
    response
        .into_reader()
        .take((cap as u64).saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|e| SlackApiError::Transport(redact_text(&e.to_string())))?;
    if buf.is_empty() {
        return Err(SlackApiError::Decode("empty avatar response".into()));
    }
    if buf.len() > cap {
        return Err(SlackApiError::Decode(format!(
            "avatar exceeds {cap} byte cap"
        )));
    }
    let magic_ext = detect_image_magic(&buf)
        .ok_or_else(|| SlackApiError::Decode("unsupported avatar image format".into()))?;
    if let Some(ext) = header_ext {
        if ext != magic_ext {
            return Err(SlackApiError::Decode(
                "avatar Content-Type does not match image magic bytes".into(),
            ));
        }
    } else if has_content_type {
        return Err(SlackApiError::Decode(
            "disallowed avatar Content-Type".into(),
        ));
    }
    Ok((buf, magic_ext))
}

fn detect_image_magic(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() >= 8 && bytes[..8] == [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A] {
        Some("png")
    } else if bytes.len() >= 3 && bytes[..3] == [0xFF, 0xD8, 0xFF] {
        Some("jpg")
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("webp")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    /// Tiny loopback HTTP server that records request line, Content-Type, and full body.
    fn spawn_single_response_server(
        response_json: &'static str,
    ) -> (String, std::thread::JoinHandle<(String, String, String)>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut raw = Vec::new();
            let mut chunk = [0u8; 4096];
            let header_end = loop {
                let n = stream.read(&mut chunk).unwrap();
                if n == 0 {
                    break raw.len();
                }
                raw.extend_from_slice(&chunk[..n]);
                if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                    break pos + 4;
                }
            };
            let head = String::from_utf8_lossy(&raw[..header_end]).into_owned();
            let content_len: usize = head
                .lines()
                .find_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    k.eq_ignore_ascii_case("content-length")
                        .then(|| v.trim().parse().ok())
                        .flatten()
                })
                .unwrap_or(0);
            while raw.len() < header_end + content_len {
                let n = stream.read(&mut chunk).unwrap();
                if n == 0 {
                    break;
                }
                raw.extend_from_slice(&chunk[..n]);
            }
            let body =
                String::from_utf8_lossy(&raw[header_end..raw.len().min(header_end + content_len)])
                    .into_owned();
            let req_line = head.lines().next().unwrap_or("").to_string();
            let content_type = head
                .lines()
                .find(|l| l.to_ascii_lowercase().starts_with("content-type:"))
                .unwrap_or("")
                .to_string();
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                response_json.len(),
                response_json
            );
            stream.write_all(resp.as_bytes()).unwrap();
            let _ = stream.flush();
            (req_line, content_type, body)
        });
        (format!("http://{addr}"), handle)
    }

    #[test]
    fn form_encoded_endpoints_send_strict_form_content_type() {
        // 1. auth.test
        let (base, h) = spawn_single_response_server(
            r#"{"ok":true,"team_id":"T01234567","team":"demo-workspace","user_id":"U0BOT12345","user":"moss","bot_id":"B01234567"}"#,
        );
        let api = HttpSlackApi::new(base);
        let auth = api
            .auth_test(concat!("xox", "b-1234567890-abcdef12345"))
            .unwrap();
        assert_eq!(auth.team, "demo-workspace");
        assert_eq!(auth.user_id, "U0BOT12345");
        let (line, ct, _) = h.join().unwrap();
        assert!(line.contains("/auth.test"), "{line}");
        assert!(
            ct.to_ascii_lowercase()
                .contains("application/x-www-form-urlencoded"),
            "auth.test MUST use form encoding: {ct}"
        );

        // 2. apps.connections.open
        let (base, h) =
            spawn_single_response_server(r#"{"ok":true,"url":"wss://mock.local/link"}"#);
        let api = HttpSlackApi::new(base);
        let conn = api
            .apps_connections_open(concat!("xap", "p-1-A01234567-1234567890-abcdef"))
            .unwrap();
        assert_eq!(conn.url, "wss://mock.local/link");
        let (line, ct, _) = h.join().unwrap();
        assert!(line.contains("/apps.connections.open"), "{line}");
        assert!(
            ct.to_ascii_lowercase()
                .contains("application/x-www-form-urlencoded"),
            "apps.connections.open MUST use form encoding: {ct}"
        );

        // 3. conversations.open
        let (base, h) =
            spawn_single_response_server(r#"{"ok":true,"channel":{"id":"D0123456789"}}"#);
        let api = HttpSlackApi::new(base);
        let dm = api
            .conversations_open(concat!("xox", "b-1234567890-abcdef12345"), "U0123456789")
            .unwrap();
        assert_eq!(dm.channel_id, "D0123456789");
        let (line, ct, body) = h.join().unwrap();
        assert!(line.contains("/conversations.open"), "{line}");
        assert!(
            ct.to_ascii_lowercase()
                .contains("application/x-www-form-urlencoded"),
            "{ct}"
        );
        assert_eq!(body, "users=U0123456789");

        // 4. users.info
        let (base, h) = spawn_single_response_server(
            r#"{"ok":true,"user":{"id":"U0123456789","name":"alice","real_name":"Alice Smith","profile":{"display_name":"Alice"}}}"#,
        );
        let api = HttpSlackApi::new(base);
        let info = api
            .users_info(concat!("xox", "b-1234567890-abcdef12345"), "U0123456789")
            .unwrap();
        assert_eq!(info.username.as_deref(), Some("alice"));
        assert_eq!(info.display_name.as_deref(), Some("Alice"));
        let (line, ct, body) = h.join().unwrap();
        assert!(line.contains("/users.info"), "{line}");
        assert!(
            ct.to_ascii_lowercase()
                .contains("application/x-www-form-urlencoded"),
            "{ct}"
        );
        assert_eq!(body, "user=U0123456789");
    }

    #[test]
    fn chat_post_message_uses_json_and_disables_unfurls() {
        let (base, h) = spawn_single_response_server(
            r#"{"ok":true,"channel":"D0123456789","ts":"1700000000.000100"}"#,
        );
        let api = HttpSlackApi::new(base);
        let res = api
            .chat_post_message(
                concat!("xox", "b-1234567890-abcdef12345"),
                &PostMessageRequest {
                    channel: "D0123456789".into(),
                    text: concat!("hello <!here> xox", "b-1234567890-abcdef12345").into(),
                    thread_ts: Some("1700000000.000050".into()),
                    blocks: None,
                },
            )
            .unwrap();
        assert_eq!(res.ts, "1700000000.000100");
        let (_, ct, body) = h.join().unwrap();
        assert!(ct.to_ascii_lowercase().contains("application/json"), "{ct}");
        let parsed: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(parsed["unfurl_links"], false);
        assert_eq!(parsed["unfurl_media"], false);
        assert_eq!(parsed["thread_ts"], "1700000000.000050");
        let sent_text = parsed["text"].as_str().unwrap();
        assert!(!sent_text.contains("xoxb-"), "{sent_text}");
        assert!(!sent_text.contains("<!here>"), "{sent_text}");
    }

    #[test]
    fn https_scheme_has_tls_backend_configured() {
        // Bind and drop an ephemeral loopback port so the connection refuses
        // immediately offline, proving `ureq` accepts `https://` with `native-tls`
        // rather than failing with "Unknown Scheme: no TLS backend is configured".
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        drop(listener);
        let api = HttpSlackApi::new(format!("https://{addr}/api"));
        let err = api
            .auth_test(concat!("xox", "b-1234567890-abcdef12345"))
            .expect_err("closed local port must fail to connect");
        let msg = err.to_string();
        assert!(
            !msg.contains("Unknown Scheme") && !msg.contains("no TLS backend"),
            "TLS backend must be configured for https:// Slack API: {msg}"
        );
    }

    /// Loopback server returning `(request_line, content_type, authorization, body)`.
    fn spawn_capturing_server(
        response_json: &'static str,
    ) -> (
        String,
        std::thread::JoinHandle<(String, String, String, String)>,
    ) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut raw = Vec::new();
            let mut chunk = [0u8; 4096];
            let header_end = loop {
                let n = stream.read(&mut chunk).unwrap();
                if n == 0 {
                    break raw.len();
                }
                raw.extend_from_slice(&chunk[..n]);
                if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                    break pos + 4;
                }
            };
            let head = String::from_utf8_lossy(&raw[..header_end]).into_owned();
            let content_len: usize = head
                .lines()
                .find_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    k.eq_ignore_ascii_case("content-length")
                        .then(|| v.trim().parse().ok())
                        .flatten()
                })
                .unwrap_or(0);
            while raw.len() < header_end + content_len {
                let n = stream.read(&mut chunk).unwrap();
                if n == 0 {
                    break;
                }
                raw.extend_from_slice(&chunk[..n]);
            }
            let body =
                String::from_utf8_lossy(&raw[header_end..raw.len().min(header_end + content_len)])
                    .into_owned();
            let req_line = head.lines().next().unwrap_or("").to_string();
            let content_type = head
                .lines()
                .find(|l| l.to_ascii_lowercase().starts_with("content-type:"))
                .unwrap_or("")
                .to_string();
            let auth = head
                .lines()
                .find(|l| l.to_ascii_lowercase().starts_with("authorization:"))
                .unwrap_or("")
                .to_string();
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                response_json.len(),
                response_json
            );
            stream.write_all(resp.as_bytes()).unwrap();
            let _ = stream.flush();
            (req_line, content_type, auth, body)
        });
        (format!("http://{addr}"), handle)
    }

    #[test]
    fn read_apis_use_form_urlencoded() {
        let token = concat!("xox", "b-1234567890-abcdef12345");
        let expected_auth = format!("Bearer {token}");

        // 1. users.list (with pagination cursor)
        let (base, h) = spawn_capturing_server(
            r#"{
                "ok": true,
                "members": [
                    {
                        "id": "U0123456789",
                        "name": "alice",
                        "deleted": false,
                        "is_bot": false,
                        "tz": "Asia/Tokyo",
                        "real_name": "Alice Demo",
                        "profile": {
                            "display_name": "Alice",
                            "real_name": "Alice Demo",
                            "title": "Staff Engineer"
                        }
                    },
                    {
                        "id": "U0BOT999999",
                        "name": "ci_bot",
                        "deleted": false,
                        "is_bot": true,
                        "profile": {"display_name": "CI Bot"}
                    },
                    {
                        "id": "USLACKBOT",
                        "name": "slackbot",
                        "deleted": false,
                        "is_bot": false,
                        "profile": {"display_name": "Slackbot"}
                    },
                    {
                        "id": "U0999999999",
                        "name": "former",
                        "deleted": true,
                        "is_bot": false,
                        "profile": {"display_name": "Former"}
                    }
                ],
                "response_metadata": {"next_cursor": "cursor-page-2"}
            }"#,
        );
        let api = HttpSlackApi::new(base);
        let users = api.users_list(token, Some("cursor-page-1")).unwrap();
        assert_eq!(users.next_cursor.as_deref(), Some("cursor-page-2"));
        assert_eq!(users.members.len(), 4);
        assert_eq!(users.members[0].id, "U0123456789");
        assert_eq!(users.members[0].username.as_deref(), Some("alice"));
        assert_eq!(users.members[0].display_name.as_deref(), Some("Alice"));
        assert_eq!(users.members[0].real_name.as_deref(), Some("Alice Demo"));
        assert_eq!(users.members[0].title.as_deref(), Some("Staff Engineer"));
        assert_eq!(users.members[0].timezone.as_deref(), Some("Asia/Tokyo"));
        assert!(users.members[0].is_active_human());
        assert!(!users.members[1].is_active_human());
        assert!(!users.members[2].is_active_human());
        assert!(!users.members[3].is_active_human());
        let (line, ct, auth, body) = h.join().unwrap();
        assert!(line.contains("/users.list"), "{line}");
        assert!(
            ct.to_ascii_lowercase()
                .contains("application/x-www-form-urlencoded"),
            "users.list MUST use form encoding: {ct}"
        );
        assert!(auth.contains(&expected_auth), "{auth}");
        assert_eq!(body, "limit=200&cursor=cursor-page-1");

        // 2. conversations.list
        let (base, h) = spawn_capturing_server(
            r#"{
                "ok": true,
                "channels": [
                    {
                        "id": "C0123456789",
                        "name": "ops-prod",
                        "is_private": false,
                        "num_members": 18,
                        "topic": {"value": "Production alerts"},
                        "purpose": {"value": "Coordinate deployments"}
                    },
                    {
                        "id": "G0123456789",
                        "name": "sec-core",
                        "is_private": true,
                        "num_members": 5,
                        "topic": {"value": ""},
                        "purpose": {"value": "Security reviews"}
                    }
                ],
                "response_metadata": {"next_cursor": "ch-next-2"}
            }"#,
        );
        let api = HttpSlackApi::new(base);
        let chans = api.conversations_list(token, Some("ch-next-1")).unwrap();
        assert_eq!(chans.next_cursor.as_deref(), Some("ch-next-2"));
        assert_eq!(chans.channels.len(), 2);
        assert_eq!(chans.channels[0].name, "ops-prod");
        assert_eq!(
            chans.channels[0].topic.as_deref(),
            Some("Production alerts")
        );
        assert_eq!(
            chans.channels[0].purpose.as_deref(),
            Some("Coordinate deployments")
        );
        assert!(!chans.channels[0].is_private);
        assert_eq!(chans.channels[0].num_members, Some(18));
        assert!(chans.channels[1].is_private);
        assert_eq!(chans.channels[1].topic, None);
        let (line, ct, auth, body) = h.join().unwrap();
        assert!(line.contains("/conversations.list"), "{line}");
        assert!(
            ct.to_ascii_lowercase()
                .contains("application/x-www-form-urlencoded"),
            "conversations.list MUST use form encoding: {ct}"
        );
        assert!(auth.contains(&expected_auth), "{auth}");
        assert_eq!(
            body,
            "types=public_channel%2Cprivate_channel&exclude_archived=true&limit=200&cursor=ch-next-1"
        );

        // 3. conversations.info
        let (base, h) = spawn_capturing_server(
            r#"{
                "ok": true,
                "channel": {
                    "id": "C0123456789",
                    "name": "ops-prod",
                    "is_private": false,
                    "num_members": 19,
                    "topic": {"value": "Release v2"},
                    "purpose": {"value": "Ops team"}
                }
            }"#,
        );
        let api = HttpSlackApi::new(base);
        let info = api.conversations_info(token, "C0123456789").unwrap();
        assert_eq!(info.id, "C0123456789");
        assert_eq!(info.name, "ops-prod");
        assert_eq!(info.topic.as_deref(), Some("Release v2"));
        assert_eq!(info.purpose.as_deref(), Some("Ops team"));
        assert_eq!(info.num_members, Some(19));
        let (line, ct, auth, body) = h.join().unwrap();
        assert!(line.contains("/conversations.info"), "{line}");
        assert!(
            ct.to_ascii_lowercase()
                .contains("application/x-www-form-urlencoded"),
            "conversations.info MUST use form encoding: {ct}"
        );
        assert!(auth.contains(&expected_auth), "{auth}");
        assert_eq!(body, "channel=C0123456789&include_num_members=true");

        // 4. conversations.replies (clamps limit to 1..=20 and returns chronological order)
        let (base, h) = spawn_capturing_server(
            r#"{
                "ok": true,
                "messages": [
                    {"ts": "1733000002.000200", "bot_id": "B01234567", "text": "second"},
                    {"ts": "1733000001.000100", "user": "U0123456789", "text": "first"}
                ]
            }"#,
        );
        let api = HttpSlackApi::new(base);
        let replies = api
            .conversations_replies(token, "C0123456789", "1733000001.000100", 50)
            .unwrap();
        assert_eq!(replies.len(), 2);
        assert_eq!(replies[0].ts, "1733000001.000100");
        assert_eq!(replies[0].user_id.as_deref(), Some("U0123456789"));
        assert_eq!(replies[0].text, "first");
        assert_eq!(replies[1].ts, "1733000002.000200");
        assert_eq!(replies[1].bot_id.as_deref(), Some("B01234567"));
        assert_eq!(replies[1].text, "second");
        let (line, ct, auth, body) = h.join().unwrap();
        assert!(line.contains("/conversations.replies"), "{line}");
        assert!(
            ct.to_ascii_lowercase()
                .contains("application/x-www-form-urlencoded"),
            "conversations.replies MUST use form encoding: {ct}"
        );
        assert!(auth.contains(&expected_auth), "{auth}");
        assert_eq!(body, "channel=C0123456789&ts=1733000001.000100&limit=20");

        // Clamping lower bound (0 -> 1)
        let (base, h) = spawn_capturing_server(r#"{"ok": true, "messages": []}"#);
        let api = HttpSlackApi::new(base);
        let _ = api
            .conversations_replies(token, "C0123456789", "1733000001.000100", 0)
            .unwrap();
        let (_, _, _, body) = h.join().unwrap();
        assert_eq!(body, "channel=C0123456789&ts=1733000001.000100&limit=1");

        // 5. conversations_replies_since passes `oldest` and paginates cursors to return the latest messages
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            let mut captured = Vec::new();
            let pages = [
                r#"{"ok":true,"messages":[{"ts":"1733007001.000100","user":"U0123456789","text":"msg-21"},{"ts":"1733007002.000100","user":"U0123456789","text":"msg-22"}],"response_metadata":{"next_cursor":"cur-page-2"}}"#,
                r#"{"ok":true,"messages":[{"ts":"1733007003.000100","user":"U0123456789","text":"msg-23"},{"ts":"1733007004.000100","user":"U0123456789","text":"msg-24"}],"response_metadata":{"next_cursor":""}}"#,
            ];
            for resp_json in pages {
                let (mut stream, _) = listener.accept().unwrap();
                let mut raw = Vec::new();
                let mut chunk = [0u8; 4096];
                let header_end = loop {
                    let n = stream.read(&mut chunk).unwrap();
                    if n == 0 {
                        break raw.len();
                    }
                    raw.extend_from_slice(&chunk[..n]);
                    if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                        break pos + 4;
                    }
                };
                let head = String::from_utf8_lossy(&raw[..header_end]).into_owned();
                let content_len: usize = head
                    .lines()
                    .find_map(|l| {
                        let (k, v) = l.split_once(':')?;
                        k.eq_ignore_ascii_case("content-length")
                            .then(|| v.trim().parse().ok())
                            .flatten()
                    })
                    .unwrap_or(0);
                while raw.len() < header_end + content_len {
                    let n = stream.read(&mut chunk).unwrap();
                    if n == 0 {
                        break;
                    }
                    raw.extend_from_slice(&chunk[..n]);
                }
                let req_body = String::from_utf8_lossy(&raw[header_end..]).into_owned();
                captured.push(req_body);
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    resp_json.len(),
                    resp_json
                );
                let _ = stream.write_all(resp.as_bytes());
            }
            captured
        });
        let paged_api = HttpSlackApi::new(format!("http://{addr}"));
        let latest = paged_api
            .conversations_replies_since(
                token,
                "D0OWNERDM01",
                "1733000001.000100",
                2,
                Some("1733007000.000000"),
            )
            .unwrap();
        let bodies = handle.join().unwrap();
        assert_eq!(bodies.len(), 2);
        assert!(
            bodies[0].contains("oldest=1733007000.000000"),
            "{}",
            bodies[0]
        );
        assert!(bodies[0].contains("limit=2"), "{}", bodies[0]);
        assert!(bodies[1].contains("cursor=cur-page-2"), "{}", bodies[1]);
        assert_eq!(latest.len(), 2);
        assert_eq!(latest[0].text, "msg-23");
        assert_eq!(latest[1].text, "msg-24");
    }

    #[test]
    fn reaction_and_assistant_status_use_json_bearer() {
        let token = concat!("xox", "b-1234567890-abcdef12345");
        let expected_auth = format!("Bearer {token}");

        // 1. reactions.add (normal ok)
        let (base, h) = spawn_capturing_server(r#"{"ok": true}"#);
        let api = HttpSlackApi::new(base);
        api.reactions_add(token, "D0123456789", "1733000001.000100", "eyes")
            .unwrap();
        let (line, ct, auth, body) = h.join().unwrap();
        assert!(line.contains("/reactions.add"), "{line}");
        assert!(ct.to_ascii_lowercase().contains("application/json"), "{ct}");
        assert!(auth.contains(&expected_auth), "{auth}");
        let parsed: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(parsed["channel"], "D0123456789");
        assert_eq!(parsed["timestamp"], "1733000001.000100");
        assert_eq!(parsed["name"], "eyes");

        // 2. reactions.add treats `already_reacted` as idempotent Ok(()).
        let (base, h) = spawn_capturing_server(r#"{"ok": false, "error": "already_reacted"}"#);
        let api = HttpSlackApi::new(base);
        api.reactions_add(token, "D0123456789", "1733000001.000100", "eyes")
            .unwrap();
        let _ = h.join().unwrap();

        // Non-idempotent reaction errors still surface as Err.
        let (base, h) = spawn_capturing_server(r#"{"ok": false, "error": "invalid_name"}"#);
        let api = HttpSlackApi::new(base);
        assert_eq!(
            api.reactions_add(token, "D0123456789", "1733000001.000100", "bad"),
            Err(SlackApiError::SlackErrorCode("invalid_name".into()))
        );
        let _ = h.join().unwrap();

        // 3. reactions.remove (normal ok + idempotent `no_reaction`).
        let (base, h) = spawn_capturing_server(r#"{"ok": true}"#);
        let api = HttpSlackApi::new(base);
        api.reactions_remove(token, "D0123456789", "1733000001.000100", "eyes")
            .unwrap();
        let (line, ct, auth, body) = h.join().unwrap();
        assert!(line.contains("/reactions.remove"), "{line}");
        assert!(ct.to_ascii_lowercase().contains("application/json"), "{ct}");
        assert!(auth.contains(&expected_auth), "{auth}");
        let parsed: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(parsed["channel"], "D0123456789");
        assert_eq!(parsed["timestamp"], "1733000001.000100");
        assert_eq!(parsed["name"], "eyes");

        let (base, h) = spawn_capturing_server(r#"{"ok": false, "error": "no_reaction"}"#);
        let api = HttpSlackApi::new(base);
        api.reactions_remove(token, "D0123456789", "1733000001.000100", "eyes")
            .unwrap();
        let _ = h.join().unwrap();

        // 4. assistant.threads.setStatus (set thinking status, then clear with "").
        let (base, h) = spawn_capturing_server(r#"{"ok": true}"#);
        let api = HttpSlackApi::new(base);
        api.assistant_threads_set_status(token, "D0123456789", "1733000001.000100", "思考中…")
            .unwrap();
        let (line, ct, auth, body) = h.join().unwrap();
        assert!(line.contains("/assistant.threads.setStatus"), "{line}");
        assert!(ct.to_ascii_lowercase().contains("application/json"), "{ct}");
        assert!(auth.contains(&expected_auth), "{auth}");
        let parsed: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(parsed["channel_id"], "D0123456789");
        assert_eq!(parsed["thread_ts"], "1733000001.000100");
        assert_eq!(parsed["status"], "思考中…");

        let (base, h) = spawn_capturing_server(r#"{"ok": true}"#);
        let api = HttpSlackApi::new(base);
        api.assistant_threads_set_status(token, "D0123456789", "1733000001.000100", "")
            .unwrap();
        let (_, ct, auth, body) = h.join().unwrap();
        assert!(ct.to_ascii_lowercase().contains("application/json"), "{ct}");
        assert!(auth.contains(&expected_auth), "{auth}");
        let parsed: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(parsed["status"], "");
    }

    type RawCapturedRequest = (String, String, String, Vec<u8>);

    fn spawn_raw_response_server(
        status_line: &'static str,
        content_type: &'static str,
        response_bytes: Vec<u8>,
    ) -> (String, std::thread::JoinHandle<RawCapturedRequest>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut raw = Vec::new();
            let mut chunk = [0u8; 4096];
            let header_end = loop {
                let n = stream.read(&mut chunk).unwrap();
                if n == 0 {
                    break raw.len();
                }
                raw.extend_from_slice(&chunk[..n]);
                if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                    break pos + 4;
                }
            };
            let head = String::from_utf8_lossy(&raw[..header_end]).into_owned();
            let content_len: usize = head
                .lines()
                .find_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    k.eq_ignore_ascii_case("content-length")
                        .then(|| v.trim().parse().ok())
                        .flatten()
                })
                .unwrap_or(0);
            while raw.len() < header_end + content_len {
                let n = stream.read(&mut chunk).unwrap();
                if n == 0 {
                    break;
                }
                raw.extend_from_slice(&chunk[..n]);
            }
            let body = raw[header_end..raw.len().min(header_end + content_len)].to_vec();
            let req_line = head.lines().next().unwrap_or("").to_string();
            let ct = head
                .lines()
                .find(|l| l.to_ascii_lowercase().starts_with("content-type:"))
                .unwrap_or("")
                .to_string();
            let auth = head
                .lines()
                .find(|l| l.to_ascii_lowercase().starts_with("authorization:"))
                .unwrap_or("")
                .to_string();
            let resp_head = format!(
                "{status_line}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                response_bytes.len()
            );
            let _ = stream.write_all(resp_head.as_bytes());
            let _ = stream.write_all(&response_bytes);
            let _ = stream.flush();
            (req_line, ct, auth, body)
        });
        (format!("http://{addr}"), handle)
    }

    #[test]
    fn external_file_upload_three_step_omits_auth_on_upload_url() {
        let token = concat!("xox", "b-1234567890-abcdef12345");
        let expected_auth = format!("Bearer {token}");
        let payload_bytes = b"# Report\n\x00binary-ok".to_vec();

        // Step 2 mock server (presigned external upload URL).
        let (upload_base, h_upload) =
            spawn_raw_response_server("HTTP/1.1 200 OK", "text/plain", b"OK - 20".to_vec());
        let upload_url = format!("{upload_base}/upload/v1/signed-token");

        // Step 1: files.getUploadURLExternal MUST use form-urlencoded + Bearer.
        let step1_json = Box::leak(
            json!({
                "ok": true,
                "upload_url": upload_url,
                "file_id": "F0123456789"
            })
            .to_string()
            .into_boxed_str(),
        );
        let (base1, h1) = spawn_capturing_server(step1_json);
        let api1 = HttpSlackApi::new(base1);
        let url_resp = api1
            .files_get_upload_url_external(
                token,
                "report.md",
                payload_bytes.len(),
                Some("markdown"),
            )
            .unwrap();
        assert_eq!(url_resp.file_id, "F0123456789");
        assert_eq!(url_resp.upload_url, upload_url);
        let (line1, ct1, auth1, body1) = h1.join().unwrap();
        assert!(line1.contains("/files.getUploadURLExternal"), "{line1}");
        assert!(
            ct1.to_ascii_lowercase()
                .contains("application/x-www-form-urlencoded"),
            "Step 1 MUST use form encoding: {ct1}"
        );
        assert!(auth1.contains(&expected_auth), "{auth1}");
        assert_eq!(
            body1,
            format!(
                "filename=report.md&length={}&snippet_type=markdown",
                payload_bytes.len()
            )
        );

        // Step 2: raw POST to upload_url MUST carry ZERO Authorization header!
        api1.upload_bytes_to_external_url(&url_resp.upload_url, &payload_bytes)
            .unwrap();
        let (line2, ct2, auth2, body2) = h_upload.join().unwrap();
        assert!(
            line2.starts_with("POST /upload/v1/signed-token "),
            "{line2}"
        );
        assert!(
            ct2.to_ascii_lowercase()
                .contains("application/octet-stream"),
            "{ct2}"
        );
        assert!(
            auth2.is_empty(),
            "Step 2 presigned upload URL MUST NOT receive Authorization header: {auth2}"
        );
        assert_eq!(body2, payload_bytes);

        // Disallowed external upload URL is rejected before any network call.
        assert!(api1
            .upload_bytes_to_external_url("https://evil.example.com/upload", &payload_bytes)
            .is_err());

        // Step 3a: files.completeUploadExternal with InitialComment (MUST NOT include `blocks`).
        let (base3a, h3a) =
            spawn_capturing_server(r#"{"ok": true, "files": [{"id": "F0123456789"}]}"#);
        let api3a = HttpSlackApi::new(base3a);
        let done = api3a
            .files_complete_upload_external(
                token,
                &CompleteUploadRequest {
                    files: vec![CompleteUploadFile {
                        id: "F0123456789".into(),
                        title: "Report <!here>".into(),
                    }],
                    channel_id: "C0123456789".into(),
                    thread_ts: Some("1733000100.000100".into()),
                    comment: UploadComment::InitialComment(
                        concat!("Summary xox", "b-1234567890-secretvalue").into(),
                    ),
                },
            )
            .unwrap();
        assert_eq!(done.file_ids, vec!["F0123456789"]);
        let (line3a, ct3a, auth3a, body3a) = h3a.join().unwrap();
        assert!(line3a.contains("/files.completeUploadExternal"), "{line3a}");
        assert!(
            ct3a.to_ascii_lowercase().contains("application/json"),
            "{ct3a}"
        );
        assert!(auth3a.contains(&expected_auth), "{auth3a}");
        let parsed3a: Value = serde_json::from_str(&body3a).unwrap();
        assert_eq!(parsed3a["channel_id"], "C0123456789");
        assert_eq!(parsed3a["thread_ts"], "1733000100.000100");
        assert!(
            parsed3a.get("blocks").is_none(),
            "must not send blocks with initial_comment"
        );
        assert!(
            parsed3a["initial_comment"]
                .as_str()
                .unwrap()
                .contains("[REDACTED]"),
            "{parsed3a}"
        );
        assert!(
            !parsed3a["files"][0]["title"]
                .as_str()
                .unwrap()
                .contains("<!here>"),
            "{parsed3a}"
        );

        // Step 3b: files.completeUploadExternal with Blocks (MUST NOT include `initial_comment`).
        let (base3b, h3b) =
            spawn_capturing_server(r#"{"ok": true, "files": [{"id": "F0123456789"}]}"#);
        let api3b = HttpSlackApi::new(base3b);
        api3b
            .files_complete_upload_external(
                token,
                &CompleteUploadRequest {
                    files: vec![CompleteUploadFile {
                        id: "F0123456789".into(),
                        title: "Report".into(),
                    }],
                    channel_id: "C0123456789".into(),
                    thread_ts: None,
                    comment: UploadComment::Blocks(vec![json!({
                        "type": "markdown",
                        "text": "See attached."
                    })]),
                },
            )
            .unwrap();
        let (_, _, _, body3b) = h3b.join().unwrap();
        let parsed3b: Value = serde_json::from_str(&body3b).unwrap();
        assert!(
            parsed3b.get("initial_comment").is_none(),
            "must not send initial_comment with blocks"
        );
        assert_eq!(parsed3b["blocks"].as_array().unwrap().len(), 1);

        // Step 4: download_private_file SSRF guard, streaming cap, and missing_scope handling.
        for bad_url in [
            "https://evil.example.com/secret.png",
            "https://files.slack.com@evil.example.com/secret.png",
            "http://169.254.169.254/latest/meta-data/",
        ] {
            assert!(
                api1.download_private_file(token, bad_url, 1024).is_err(),
                "must reject non-Slack download URL without network call: {bad_url}"
            );
        }

        // Exact max_bytes download succeeds and carries Bearer token.
        let (dl_base, h_dl) =
            spawn_raw_response_server("HTTP/1.1 200 OK", "image/png", vec![0xAB; 64]);
        let got = api1
            .download_private_file(token, &format!("{dl_base}/files-pri/img.png"), 64)
            .unwrap();
        assert_eq!(got, vec![0xAB; 64]);
        let (_, _, dl_auth, _) = h_dl.join().unwrap();
        assert!(dl_auth.contains(&expected_auth), "{dl_auth}");

        // Over max_bytes (65 > 64) fails cleanly with file_too_large.
        let (dl_big_base, h_big) =
            spawn_raw_response_server("HTTP/1.1 200 OK", "application/octet-stream", vec![1u8; 65]);
        let err_big = api1
            .download_private_file(token, &format!("{dl_big_base}/files-pri/big.bin"), 64)
            .unwrap_err();
        assert_eq!(
            err_big,
            SlackApiError::SlackErrorCode("file_too_large".into())
        );
        let _ = h_big.join().unwrap();

        // HTML login page returned by Slack when `files:read` is missing maps to `is_missing_scope()`.
        let (dl_html_base, h_html) = spawn_raw_response_server(
            "HTTP/1.1 200 OK",
            "text/html; charset=utf-8",
            b"<html><body>Sign in to Slack</body></html>".to_vec(),
        );
        let err_html = api1
            .download_private_file(token, &format!("{dl_html_base}/files-pri/doc.pdf"), 1024)
            .unwrap_err();
        assert!(err_html.is_missing_scope(), "{err_html:?}");
        let _ = h_html.join().unwrap();

        // HTTP 403 maps to `is_missing_scope()`.
        let (dl_403_base, h_403) =
            spawn_raw_response_server("HTTP/1.1 403 Forbidden", "text/plain", b"denied".to_vec());
        let err_403 = api1
            .download_private_file(token, &format!("{dl_403_base}/files-pri/doc.pdf"), 1024)
            .unwrap_err();
        assert!(err_403.is_missing_scope(), "{err_403:?}");
        let _ = h_403.join().unwrap();
    }

    #[test]
    fn canvas_apis_use_json_bearer_and_classify_free_plan() {
        let token = concat!("xox", "b-1234567890-abcdef12345");
        let expected_auth = format!("Bearer {token}");

        // 1. canvases.create sends JSON + Bearer with sanitized title & markdown and parses canvas_id + url.
        let (base1, h1) = spawn_capturing_server(
            r#"{"ok": true, "canvas_id": "F0CANVAS001", "url": "https://demo.slack.com/docs/T0123/F0CANVAS001"}"#,
        );
        let api1 = HttpSlackApi::new(base1);
        let created = api1
            .canvases_create(
                token,
                "Audit <!here>",
                concat!("### Findings\nToken xox", "b-1234567890-secretvalue999"),
            )
            .unwrap();
        assert_eq!(created.canvas_id, "F0CANVAS001");
        assert_eq!(
            created.url.as_deref(),
            Some("https://demo.slack.com/docs/T0123/F0CANVAS001")
        );
        let (line1, ct1, auth1, body1) = h1.join().unwrap();
        assert!(line1.contains("/canvases.create"), "{line1}");
        assert!(
            ct1.to_ascii_lowercase().contains("application/json"),
            "canvases.create MUST use JSON: {ct1}"
        );
        assert!(auth1.contains(&expected_auth), "{auth1}");
        let parsed1: Value = serde_json::from_str(&body1).unwrap();
        assert_eq!(parsed1["title"], "Audit `@here`");
        assert_eq!(parsed1["document_content"]["type"], "markdown");
        let md_sent = parsed1["document_content"]["markdown"].as_str().unwrap();
        assert!(md_sent.contains("[REDACTED]"), "{md_sent}");
        assert!(!md_sent.contains("xoxb-"), "{md_sent}");

        // Also supports `canvas_url` field fallback when `url` is absent.
        let (base1b, h1b) = spawn_capturing_server(
            r#"{"ok": true, "canvas_id": "F0CANVAS002", "canvas_url": "https://demo.slack.com/docs/T0123/F0CANVAS002"}"#,
        );
        let created_b = HttpSlackApi::new(base1b)
            .canvases_create(token, "Report", "# Hello")
            .unwrap();
        assert_eq!(created_b.canvas_id, "F0CANVAS002");
        assert_eq!(
            created_b.url.as_deref(),
            Some("https://demo.slack.com/docs/T0123/F0CANVAS002")
        );
        let _ = h1b.join().unwrap();

        // 2. canvases.access.set sends JSON + Bearer with canvas_id, access_level, and channel_ids.
        let (base2, h2) = spawn_capturing_server(r#"{"ok": true}"#);
        let api2 = HttpSlackApi::new(base2);
        api2.canvases_access_set(token, "F0CANVAS001", &["C0123456789".to_string()], "read")
            .unwrap();
        let (line2, ct2, auth2, body2) = h2.join().unwrap();
        assert!(line2.contains("/canvases.access.set"), "{line2}");
        assert!(
            ct2.to_ascii_lowercase().contains("application/json"),
            "canvases.access.set MUST use JSON: {ct2}"
        );
        assert!(auth2.contains(&expected_auth), "{auth2}");
        let parsed2: Value = serde_json::from_str(&body2).unwrap();
        assert_eq!(parsed2["canvas_id"], "F0CANVAS001");
        assert_eq!(parsed2["access_level"], "read");
        assert_eq!(parsed2["channel_ids"], json!(["C0123456789"]));
        assert!(
            parsed2.get("user_ids").is_none(),
            "channel canvases.access.set must not send user_ids: {parsed2}"
        );

        // 2b. canvases.access.set_users sends user_ids (NOT channel_ids) for DM targets.
        let (base2b, h2b) = spawn_capturing_server(r#"{"ok": true}"#);
        let api2b = HttpSlackApi::new(base2b);
        api2b
            .canvases_access_set_users(token, "F0CANVAS001", &["U0123456789".to_string()], "read")
            .unwrap();
        let (line2b, ct2b, auth2b, body2b) = h2b.join().unwrap();
        assert!(line2b.contains("/canvases.access.set"), "{line2b}");
        assert!(
            ct2b.to_ascii_lowercase().contains("application/json"),
            "canvases.access.set_users MUST use JSON: {ct2b}"
        );
        assert!(auth2b.contains(&expected_auth), "{auth2b}");
        let parsed2b: Value = serde_json::from_str(&body2b).unwrap();
        assert_eq!(parsed2b["canvas_id"], "F0CANVAS001");
        assert_eq!(parsed2b["access_level"], "read");
        assert_eq!(parsed2b["user_ids"], json!(["U0123456789"]));
        assert!(
            parsed2b.get("channel_ids").is_none(),
            "DM canvases.access.set_users must NOT send channel_ids: {parsed2b}"
        );

        // 3. Free-plan response classifies cleanly as `is_canvas_unavailable()`.
        let (base3, h3) = spawn_capturing_server(
            r#"{"ok": false, "error": "free_teams_cannot_create_standalone_canvases"}"#,
        );
        let err = HttpSlackApi::new(base3)
            .canvases_create(token, "Report", "# Hello")
            .unwrap_err();
        assert!(err.is_canvas_unavailable(), "{err:?}");
        let _ = h3.join().unwrap();

        for code in [
            "free_teams_cannot_create_standalone_canvases",
            "missing_scope",
            "paid_only",
            "plan_upgrade_required",
            "feature_not_enabled",
            "not_allowed_token_type",
        ] {
            assert!(
                SlackApiError::SlackErrorCode(code.into()).is_canvas_unavailable(),
                "expected `{code}` to classify as canvas unavailable"
            );
        }
        for other in [
            SlackApiError::SlackErrorCode("canvas_editing_failed".into()),
            SlackApiError::SlackErrorCode("channel_not_found".into()),
            SlackApiError::RateLimited {
                retry_after_secs: 5,
            },
            SlackApiError::Transport("timeout".into()),
            SlackApiError::Decode("bad json".into()),
        ] {
            assert!(
                !other.is_canvas_unavailable(),
                "unexpected canvas-unavailable classification for {other:?}"
            );
        }

        // 4. `should_fallback_canvas_to_file()` covers creation/editing/content errors too,
        //    while keeping fatal auth, rate-limits, and transport errors distinct.
        for fallback_err in [
            SlackApiError::SlackErrorCode("canvas_creation_failed".into()),
            SlackApiError::SlackErrorCode("canvas_editing_failed".into()),
            SlackApiError::SlackErrorCode("canvas_content_too_large".into()),
            SlackApiError::SlackErrorCode("free_teams_cannot_create_standalone_canvases".into()),
            SlackApiError::SlackErrorCode("missing_scope".into()),
            SlackApiError::SlackErrorCode("invalid_arguments".into()),
            SlackApiError::SlackErrorCode("internal_error".into()),
            SlackApiError::Decode("canvases.create missing canvas_id".into()),
        ] {
            assert!(
                fallback_err.should_fallback_canvas_to_file(),
                "expected fallback to file upload for {fallback_err:?}"
            );
        }
        for no_fallback_err in [
            SlackApiError::SlackErrorCode("invalid_auth".into()),
            SlackApiError::SlackErrorCode("token_revoked".into()),
            SlackApiError::RateLimited {
                retry_after_secs: 5,
            },
            SlackApiError::Transport("connection reset".into()),
        ] {
            assert!(
                !no_fallback_err.should_fallback_canvas_to_file(),
                "did not expect canvas->file fallback for {no_fallback_err:?}"
            );
        }
    }

    fn spawn_response_server_with_headers(
        extra_headers: &'static str,
        response_json: &'static str,
    ) -> (String, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut raw = Vec::new();
            let mut chunk = [0u8; 4096];
            loop {
                let n = stream.read(&mut chunk).unwrap();
                if n == 0 {
                    break;
                }
                raw.extend_from_slice(&chunk[..n]);
                if raw.windows(4).any(|w| w == b"\r\n\r\n") {
                    break;
                }
            }
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n{extra_headers}Content-Length: {}\r\nConnection: close\r\n\r\n{}",
                response_json.len(),
                response_json
            );
            stream.write_all(resp.as_bytes()).unwrap();
            let _ = stream.flush();
        });
        (format!("http://{addr}"), handle)
    }

    #[test]
    fn auth_test_parses_x_oauth_scopes_header_and_detects_file_scopes() {
        let body = r#"{"ok":true,"team_id":"T01234567","team":"demo-workspace","user_id":"U0BOT12345","user":"moss","bot_id":"B01234567"}"#;

        // 1. Both files:read and files:write present (mixed case + whitespace + duplicates).
        let (base, h) = spawn_response_server_with_headers(
            "X-OAuth-Scopes: chat:write, FILES:READ , files:write, files:read\r\n",
            body,
        );
        let auth = HttpSlackApi::new(base)
            .auth_test(concat!("xox", "b-1234567890-abcdef12345"))
            .unwrap();
        h.join().unwrap();
        assert_eq!(
            auth.oauth_scopes,
            vec!["chat:write", "files:read", "files:write"]
        );
        assert!(auth.has_file_scopes());

        // 2. Only files:read present -> has_file_scopes() MUST be false.
        let (base, h) =
            spawn_response_server_with_headers("x-oauth-scopes: chat:write, files:read\r\n", body);
        let auth = HttpSlackApi::new(base)
            .auth_test(concat!("xox", "b-1234567890-abcdef12345"))
            .unwrap();
        h.join().unwrap();
        assert_eq!(auth.oauth_scopes, vec!["chat:write", "files:read"]);
        assert!(!auth.has_file_scopes());

        // 3. No X-OAuth-Scopes header -> empty oauth_scopes, has_file_scopes() == false.
        let (base, h) = spawn_response_server_with_headers("", body);
        let auth = HttpSlackApi::new(base)
            .auth_test(concat!("xox", "b-1234567890-abcdef12345"))
            .unwrap();
        h.join().unwrap();
        assert!(auth.oauth_scopes.is_empty());
        assert!(!auth.has_file_scopes());
    }

    #[test]
    fn users_info_extracts_avatar_url_with_priority_and_downloads_avatar() {
        // 1. Prefers image_192 when present.
        let body_192 = r#"{"ok":true,"user":{"id":"U0BOT12345","name":"moss","real_name":"Moss Bot","profile":{"display_name":"Moss","real_name":"Moss Bot","image_72":"https://avatars.slack-edge.com/a_72.png","image_192":"https://avatars.slack-edge.com/a_192.png","image_512":"https://avatars.slack-edge.com/a_512.png"}}}"#;
        let (base, h) = spawn_single_response_server(body_192);
        let info = HttpSlackApi::new(base)
            .users_info(concat!("xox", "b-1234567890-abcdef12345"), "U0BOT12345")
            .unwrap();
        let _ = h.join().unwrap();
        assert_eq!(info.display_name.as_deref(), Some("Moss"));
        assert_eq!(
            info.avatar_url.as_deref(),
            Some("https://avatars.slack-edge.com/a_192.png")
        );

        // 2. Falls back to image_72 when image_192 is empty/missing.
        let body_72 = r#"{"ok":true,"user":{"id":"U0BOT12345","name":"moss","profile":{"image_192":"  ","image_72":"https://avatars.slack-edge.com/a_72.jpg","image_512":"https://avatars.slack-edge.com/a_512.jpg"}}}"#;
        let (base, h) = spawn_single_response_server(body_72);
        let info = HttpSlackApi::new(base)
            .users_info(concat!("xox", "b-1234567890-abcdef12345"), "U0BOT12345")
            .unwrap();
        let _ = h.join().unwrap();
        assert_eq!(
            info.avatar_url.as_deref(),
            Some("https://avatars.slack-edge.com/a_72.jpg")
        );

        // 3. Falls back to image_512 when both image_192 and image_72 are absent.
        let body_512 = r#"{"ok":true,"user":{"id":"U0BOT12345","name":"moss","profile":{"image_512":"https://avatars.slack-edge.com/a_512.webp"}}}"#;
        let (base, h) = spawn_single_response_server(body_512);
        let info = HttpSlackApi::new(base)
            .users_info(concat!("xox", "b-1234567890-abcdef12345"), "U0BOT12345")
            .unwrap();
        let _ = h.join().unwrap();
        assert_eq!(
            info.avatar_url.as_deref(),
            Some("https://avatars.slack-edge.com/a_512.webp")
        );

        // 4. download_avatar_bytes accepts valid PNG from loopback (debug) and rejects bad MIME / SSRF host.
        assert!(download_avatar_bytes("https://evil.example/a.png", BOT_AVATAR_MAX_BYTES).is_err());

        let png_bytes: Vec<u8> = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0];
        let png_clone = png_bytes.clone();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut raw = Vec::new();
            let mut chunk = [0u8; 2048];
            loop {
                let n = stream.read(&mut chunk).unwrap_or(0);
                if n == 0 {
                    break;
                }
                raw.extend_from_slice(&chunk[..n]);
                if raw.windows(4).any(|w| w == b"\r\n\r\n") {
                    break;
                }
            }
            let req = String::from_utf8_lossy(&raw).to_ascii_lowercase();
            assert!(
                !req.contains("authorization:"),
                "avatar fetch must NEVER send Authorization header"
            );
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                png_clone.len()
            );
            stream.write_all(head.as_bytes()).unwrap();
            stream.write_all(&png_clone).unwrap();
            let _ = stream.flush();
        });
        let (got, ext) =
            download_avatar_bytes(&format!("http://{addr}/bot.png"), BOT_AVATAR_MAX_BYTES).unwrap();
        srv.join().unwrap();
        assert_eq!(ext, "png");
        assert_eq!(got, png_bytes);
    }

    #[test]
    fn conversations_history_clamps_params_decodes_cursor_and_extracts_file_metadata() {
        const RESP_BODY: &str = r#"{
            "ok": true,
            "has_more": true,
            "response_metadata": { "next_cursor": "bmV4dF9wYWdl" },
            "messages": [
                {
                    "ts": "1733000500.000100",
                    "thread_ts": "1733000100.000100",
                    "user": "U0123456789",
                    "text": "Uploaded architecture diagram",
                    "files": [
                        {
                            "name": "arch.png",
                            "mimetype": "image/png",
                            "size": 42010
                        }
                    ],
                    "attachments": [
                        { "title": "Build #42", "fallback": "fallback text" }
                    ]
                },
                {
                    "ts": "1733000400.000100",
                    "bot_id": "B01234567",
                    "subtype": "bot_message",
                    "text": "CI green"
                }
            ]
        }"#;

        let (base, handle) = spawn_single_response_server(RESP_BODY);
        let api = HttpSlackApi::new(base);
        let page = api
            .conversations_history(
                concat!("xox", "b-1234567890-abcdef12345"),
                "C0123456789",
                500, // clamped to 100
                Some("1733000000.000000"),
                Some("1733000600.000000"),
                Some("cGFnZTE="),
            )
            .unwrap();
        let (req_line, content_type, body) = handle.join().unwrap();

        assert!(
            req_line.starts_with("POST /conversations.history "),
            "{req_line}"
        );
        assert!(
            content_type
                .to_ascii_lowercase()
                .contains("application/x-www-form-urlencoded"),
            "{content_type}"
        );
        assert!(body.contains("channel=C0123456789"), "{body}");
        assert!(body.contains("limit=100"), "{body}");
        assert!(body.contains("inclusive=false"), "{body}");
        assert!(body.contains("oldest=1733000000.000000"), "{body}");
        assert!(body.contains("latest=1733000600.000000"), "{body}");
        assert!(body.contains("cursor=cGFnZTE%3D"), "{body}");

        assert!(page.has_more);
        assert_eq!(page.next_cursor.as_deref(), Some("bmV4dF9wYWdl"));
        assert_eq!(page.messages.len(), 2);
        let m0 = &page.messages[0];
        assert_eq!(m0.ts, "1733000500.000100");
        assert_eq!(m0.thread_ts.as_deref(), Some("1733000100.000100"));
        assert_eq!(m0.files.len(), 1);
        assert_eq!(m0.files[0].name, "arch.png");
        assert_eq!(m0.files[0].mimetype.as_deref(), Some("image/png"));
        assert_eq!(m0.files[0].size, Some(42010));
        assert_eq!(m0.attachments_summary, vec!["Build #42"]);
        let m1 = &page.messages[1];
        assert_eq!(m1.bot_id.as_deref(), Some("B01234567"));
        assert_eq!(m1.subtype.as_deref(), Some("bot_message"));
    }

    #[test]
    fn conversations_fetch_message_queries_exact_ts_inclusively() {
        const RESP_BODY: &str = r#"{
            "ok": true,
            "messages": [
                {
                    "ts": "1733000500.000100",
                    "user": "U0BOTUSER01",
                    "text": "Ready to cut over the primary route?"
                }
            ]
        }"#;
        let (base, handle) = spawn_single_response_server(RESP_BODY);
        let api = HttpSlackApi::new(base);
        let msg = api
            .conversations_fetch_message(
                concat!("xox", "b-1234567890-abcdef12345"),
                "D0OWNERDM01",
                "1733000500.000100",
            )
            .unwrap()
            .expect("expected exact message match");
        let (req_line, _ct, body) = handle.join().unwrap();
        assert!(
            req_line.starts_with("POST /conversations.history "),
            "{req_line}"
        );
        assert!(body.contains("channel=D0OWNERDM01"), "{body}");
        assert!(body.contains("oldest=1733000500.000100"), "{body}");
        assert!(body.contains("latest=1733000500.000100"), "{body}");
        assert!(body.contains("inclusive=true"), "{body}");
        assert!(body.contains("limit=1"), "{body}");
        assert_eq!(msg.ts, "1733000500.000100");
        assert_eq!(msg.user_id.as_deref(), Some("U0BOTUSER01"));
        assert_eq!(msg.text, "Ready to cut over the primary route?");
    }

    #[test]
    fn chat_get_permalink_sends_get_query_and_decodes_url() {
        const RESP_BODY: &str = r#"{
            "ok": true,
            "channel": "C0123456789",
            "permalink": "https://example.slack.com/archives/C0123456789/p1733000500000100"
        }"#;
        let (base, handle) = spawn_single_response_server(RESP_BODY);
        let api = HttpSlackApi::new(base);
        let link = api
            .chat_get_permalink(
                concat!("xox", "b-1234567890-abcdef12345"),
                "C0123456789",
                "1733000500.000100",
            )
            .unwrap();
        let (req_line, _content_type, _body) = handle.join().unwrap();
        assert!(
            req_line.starts_with(
                "GET /chat.getPermalink?channel=C0123456789&message_ts=1733000500.000100 "
            ),
            "{req_line}"
        );
        assert_eq!(
            link,
            "https://example.slack.com/archives/C0123456789/p1733000500000100"
        );

        let (err_base, err_handle) =
            spawn_single_response_server(r#"{"ok": false, "error": "message_not_found"}"#);
        let err_api = HttpSlackApi::new(err_base);
        let err = err_api
            .chat_get_permalink(
                concat!("xox", "b-1234567890-abcdef12345"),
                "C0123456789",
                "1733000500.000100",
            )
            .unwrap_err();
        let _ = err_handle.join();
        assert_eq!(
            err,
            SlackApiError::SlackErrorCode("message_not_found".into())
        );
    }

    #[test]
    fn chat_stream_methods_enforce_sanitize_outbound() {
        let bot_tok = concat!("xox", "b-1234567890-abcdef12345");
        let leaked = format!(
            "Heads up <!here> <!channel> token={}",
            concat!("xox", "b-9999999999-secretvalue999")
        );

        // 1. chat.startStream
        let (base1, h1) = spawn_single_response_server(
            r#"{"ok": true, "channel": "D0123456789", "ts": "1733000500.000100"}"#,
        );
        let api1 = HttpSlackApi::new(base1);
        let resp = api1
            .chat_start_stream(
                bot_tok,
                &StartStreamRequest {
                    channel: "D0123456789".into(),
                    thread_ts: Some("1733000500.000010".into()),
                    recipient_user_id: None,
                    recipient_team_id: None,
                    markdown_text: Some(leaked.clone()),
                },
            )
            .unwrap();
        assert_eq!(resp.ts, "1733000500.000100");
        let (_, _, body1) = h1.join().unwrap();
        assert!(!body1.contains("secretvalue999"), "{body1}");
        assert!(!body1.contains("<!here>"), "{body1}");
        assert!(!body1.contains("<!channel>"), "{body1}");
        assert!(body1.contains("[REDACTED]"), "{body1}");

        // 2. chat.appendStream
        let (base2, h2) = spawn_single_response_server(r#"{"ok": true}"#);
        let api2 = HttpSlackApi::new(base2);
        api2.chat_append_stream(
            bot_tok,
            &AppendStreamRequest {
                channel: "D0123456789".into(),
                ts: "1733000500.000100".into(),
                markdown_text: Some(leaked.clone()),
            },
        )
        .unwrap();
        let (_, _, body2) = h2.join().unwrap();
        assert!(!body2.contains("secretvalue999"), "{body2}");
        assert!(!body2.contains("<!here>"), "{body2}");
        assert!(body2.contains("[REDACTED]"), "{body2}");

        // 3. chat.stopStream
        let (base3, h3) = spawn_single_response_server(r#"{"ok": true}"#);
        let api3 = HttpSlackApi::new(base3);
        api3.chat_stop_stream(
            bot_tok,
            &StopStreamRequest {
                channel: "D0123456789".into(),
                ts: "1733000500.000100".into(),
                markdown_text: Some(leaked),
                blocks: None,
            },
        )
        .unwrap();
        let (_, _, body3) = h3.join().unwrap();
        assert!(!body3.contains("secretvalue999"), "{body3}");
        assert!(!body3.contains("<!channel>"), "{body3}");
        assert!(body3.contains("[REDACTED]"), "{body3}");
    }

    fn spawn_sequence_server(
        responses: Vec<(&'static str, &'static str, &'static str)>,
    ) -> (String, std::thread::JoinHandle<usize>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            let mut served = 0usize;
            for (status, extra_headers, body) in responses {
                let (mut stream, _) = listener.accept().unwrap();
                let mut raw = Vec::new();
                let mut chunk = [0u8; 4096];
                let header_end = loop {
                    let n = stream.read(&mut chunk).unwrap_or(0);
                    if n == 0 {
                        break raw.len();
                    }
                    raw.extend_from_slice(&chunk[..n]);
                    if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                        break pos + 4;
                    }
                };
                let head = String::from_utf8_lossy(&raw[..header_end]);
                let content_len: usize = head
                    .lines()
                    .find_map(|l| {
                        let (k, v) = l.split_once(':')?;
                        k.eq_ignore_ascii_case("content-length")
                            .then(|| v.trim().parse().ok())
                            .flatten()
                    })
                    .unwrap_or(0);
                while raw.len() < header_end + content_len {
                    let n = stream.read(&mut chunk).unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    raw.extend_from_slice(&chunk[..n]);
                }
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\n{extra_headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                stream.write_all(resp.as_bytes()).unwrap();
                let _ = stream.flush();
                served += 1;
            }
            served
        });
        (format!("http://{addr}"), handle)
    }

    #[test]
    fn http_429_retries_idempotent_reads_bounded_and_surfaces_on_post_or_large_delay() {
        let bot_tok = concat!("xox", "b-1234567890-abcdef12345");

        // 1. Idempotent GET (`chat.getPermalink`) retries transient 429 (Retry-After: 0) and succeeds.
        let (base1, h1) = spawn_sequence_server(vec![
            (
                "429 Too Many Requests",
                "Retry-After: 0\r\n",
                r#"{"ok":false,"error":"ratelimited"}"#,
            ),
            (
                "200 OK",
                "",
                r#"{"ok":true,"permalink":"https://demo.slack.com/archives/D0123456789/p1733000500000100"}"#,
            ),
        ]);
        let link = HttpSlackApi::new(base1)
            .chat_get_permalink(bot_tok, "D0123456789", "1733000500.000100")
            .unwrap();
        assert!(link.contains("p1733000500000100"));
        assert_eq!(h1.join().unwrap(), 2);

        // 2. Idempotent form read (`users.info`) retries transient 429 (Retry-After: 0) and succeeds.
        let (base2, h2) = spawn_sequence_server(vec![
            (
                "429 Too Many Requests",
                "Retry-After: 0\r\n",
                r#"{"ok":false,"error":"ratelimited"}"#,
            ),
            (
                "200 OK",
                "",
                r#"{"ok":true,"user":{"id":"U0123456789","name":"alice","profile":{"display_name":"Alice"}}}"#,
            ),
        ]);
        let info = HttpSlackApi::new(base2)
            .users_info(bot_tok, "U0123456789")
            .unwrap();
        assert_eq!(info.display_name.as_deref(), Some("Alice"));
        assert_eq!(h2.join().unwrap(), 2);

        // 3. Large Retry-After (> 10s cap) surfaces immediately without sleeping or retrying.
        let (base3, h3) = spawn_sequence_server(vec![(
            "429 Too Many Requests",
            "Retry-After: 30\r\n",
            r#"{"ok":false,"error":"ratelimited"}"#,
        )]);
        let err3 = HttpSlackApi::new(base3)
            .users_info(bot_tok, "U0123456789")
            .unwrap_err();
        assert_eq!(
            err3,
            SlackApiError::RateLimited {
                retry_after_secs: 30
            }
        );
        assert_eq!(h3.join().unwrap(), 1);

        // 4. Non-idempotent POST (`chat.postMessage`) NEVER auto-retries 429 (surfaces cleanly).
        let (base4, h4) = spawn_sequence_server(vec![(
            "429 Too Many Requests",
            "Retry-After: 0\r\n",
            r#"{"ok":false,"error":"ratelimited"}"#,
        )]);
        let err4 = HttpSlackApi::new(base4)
            .chat_post_message(
                bot_tok,
                &PostMessageRequest {
                    channel: "D0123456789".into(),
                    text: "hello".into(),
                    thread_ts: None,
                    blocks: None,
                },
            )
            .unwrap_err();
        assert_eq!(
            err4,
            SlackApiError::RateLimited {
                retry_after_secs: 0
            }
        );
        assert_eq!(h4.join().unwrap(), 1);
    }

    #[test]
    fn second_request_after_keep_alive_still_enforces_read_timeout() {
        // Regression test for `ureq 2.x` pool `Stream::reset()` wiping `SO_RCVTIMEO` to `None`:
        // Server accepts connection #1 with `Connection: keep-alive` and returns 200 OK, then
        // holds connection #2 silent forever. Because idle pooling is disabled, request #2 MUST
        // open a fresh socket with bounded `SO_RCVTIMEO` and time out promptly.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let server = std::thread::spawn(move || {
            let mut held_sockets = Vec::new();
            // Request 1: reply with HTTP/1.1 keep-alive (which would have been pooled previously).
            if let Ok((mut s1, _)) = listener.accept() {
                let mut buf = [0u8; 4096];
                let _ = s1.read(&mut buf);
                let body = r#"{"ok":true,"team":"T","team_id":"T1","user":"bot","user_id":"U1"}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: keep-alive\r\nContent-Length: {}\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = s1.write_all(resp.as_bytes());
                let _ = s1.flush();
                held_sockets.push(s1);
            }
            // Request 2: accept and stall silently until the client times out.
            if let Ok((mut s2, _)) = listener.accept() {
                let mut buf = [0u8; 4096];
                let _ = s2.read(&mut buf);
                held_sockets.push(s2);
            }
            let _ = done_rx.recv_timeout(Duration::from_secs(5));
            drop(held_sockets);
        });

        let api = HttpSlackApi::with_timeouts(
            format!("http://{addr}"),
            Duration::from_secs(2),
            Duration::from_millis(250),
            Duration::from_secs(2),
        );
        let bot_tok = concat!("xox", "b-1234567890-keepalivetest");
        api.auth_test(bot_tok)
            .expect("first keep-alive call succeeds");

        let started = std::time::Instant::now();
        let err = api
            .auth_test(bot_tok)
            .expect_err("second stalled call must time out instead of hanging forever");
        let elapsed = started.elapsed();
        assert!(
            matches!(err, SlackApiError::Transport(_)),
            "expected Transport timeout error, got {err:?}"
        );
        assert!(
            elapsed < Duration::from_secs(3),
            "second request hung for {elapsed:?} instead of respecting 250ms read timeout"
        );

        let _ = done_tx.send(());
        let _ = server.join();
    }

    #[test]
    fn users_info_and_users_list_parse_tz_offset_and_status_fields() {
        let token = concat!("xox", "b-1234567890-abcdef12345");

        let (base, h) = spawn_capturing_server(
            r#"{
                "ok": true,
                "user": {
                    "id": "U0123456789",
                    "name": "alice",
                    "tz": "Asia/Shanghai",
                    "tz_offset": 28800,
                    "real_name": "Alice Demo",
                    "profile": {
                        "display_name": "Alice",
                        "status_emoji": ":palm_tree:",
                        "status_text": "On vacation"
                    }
                }
            }"#,
        );
        let api = HttpSlackApi::new(base);
        let info = api.users_info(token, "U0123456789").unwrap();
        assert_eq!(info.tz.as_deref(), Some("Asia/Shanghai"));
        assert_eq!(info.tz_offset, Some(28_800));
        assert_eq!(info.status_emoji.as_deref(), Some(":palm_tree:"));
        assert_eq!(info.status_text.as_deref(), Some("On vacation"));
        let _ = h.join().unwrap();

        let (base, h) = spawn_capturing_server(
            r#"{
                "ok": true,
                "members": [
                    {
                        "id": "U0222222222",
                        "name": "bob",
                        "deleted": false,
                        "is_bot": false,
                        "tz": "America/Los_Angeles",
                        "tz_offset": -25200,
                        "profile": {
                            "display_name": "Bob",
                            "status_emoji": ":calendar:",
                            "status_text": "In a meeting"
                        }
                    },
                    {
                        "id": "U0333333333",
                        "name": "carol",
                        "deleted": false,
                        "is_bot": false,
                        "tz": "UTC",
                        "tz_offset": 0,
                        "profile": {
                            "display_name": "Carol",
                            "status_emoji": "",
                            "status_text": "   "
                        }
                    }
                ]
            }"#,
        );
        let api = HttpSlackApi::new(base);
        let list = api.users_list(token, None).unwrap();
        assert_eq!(list.members.len(), 2);
        assert_eq!(
            list.members[0].timezone.as_deref(),
            Some("America/Los_Angeles")
        );
        assert_eq!(list.members[0].tz_offset, Some(-25_200));
        assert_eq!(list.members[0].status_emoji.as_deref(), Some(":calendar:"));
        assert_eq!(list.members[0].status_text.as_deref(), Some("In a meeting"));
        assert_eq!(list.members[1].tz_offset, Some(0));
        assert_eq!(list.members[1].status_emoji, None);
        assert_eq!(list.members[1].status_text, None);
        let _ = h.join().unwrap();
    }

    #[test]
    fn users_get_presence_sends_form_encoded_and_parses_fields() {
        let token = concat!("xox", "b-1234567890-abcdef12345");
        let (base, h) = spawn_capturing_server(
            r#"{
                "ok": true,
                "presence": "active",
                "online": true,
                "auto_away": false,
                "manual_away": false
            }"#,
        );
        let api = HttpSlackApi::new(base);
        let resp = api.users_get_presence(token, "U0123456789").unwrap();
        assert_eq!(resp.presence, "active");
        assert_eq!(resp.online, Some(true));
        assert_eq!(resp.auto_away, Some(false));
        assert_eq!(resp.manual_away, Some(false));
        let (line, ct, auth, body) = h.join().unwrap();
        assert!(line.contains("/users.getPresence"), "{line}");
        assert!(
            ct.to_ascii_lowercase()
                .contains("application/x-www-form-urlencoded"),
            "users.getPresence MUST use form encoding: {ct}"
        );
        assert!(auth.contains(token), "{auth}");
        assert_eq!(body, "user=U0123456789");
    }

    #[test]
    fn preserves_slack_error_detail_and_response_metadata_while_keeping_code_classifiers() {
        let token = concat!("xox", "b-1234567890-abcdef12345");
        let leaked = concat!("xox", "b-9999999999-secretleak12345");
        let payload = format!(
            r#"{{
                "ok": false,
                "error": "canvas_creation_failed",
                "detail": "Malformed markdown table near token {leaked}",
                "response_metadata": {{
                    "messages": ["[ERROR] invalid table separator"]
                }}
            }}"#
        );
        let payload_static: &'static str = Box::leak(payload.into_boxed_str());
        let (base, h) = spawn_capturing_server(payload_static);
        let api = HttpSlackApi::new(base);
        let err = api
            .canvases_create(token, "Brief", "# Brief\n")
            .expect_err("expected canvas_creation_failed error");
        let _ = h.join().unwrap();

        assert_eq!(err.error_code(), Some("canvas_creation_failed"));
        let detail = err.error_detail().expect("diagnostic detail preserved");
        assert!(detail.contains("Malformed markdown table"), "{detail}");
        assert!(
            detail.contains("[ERROR] invalid table separator"),
            "{detail}"
        );
        assert!(detail.contains("[REDACTED]"), "{detail}");
        assert!(!detail.contains("secretleak12345"), "{detail}");
        assert!(err.should_fallback_canvas_to_file());
        assert!(!err.is_fatal_auth());
        let rendered = err.to_string();
        assert!(
            rendered.starts_with("Slack API error: canvas_creation_failed (detail: "),
            "{rendered}"
        );

        // Classifiers must also match canonical error codes when detail is attached.
        let auth_err = SlackApiError::SlackErrorCode("invalid_auth (detail: token rotated)".into());
        assert_eq!(auth_err.error_code(), Some("invalid_auth"));
        assert!(auth_err.is_fatal_auth());
        assert!(!auth_err.should_fallback_canvas_to_file());

        let scope_err =
            SlackApiError::SlackErrorCode("missing_scope (detail: needed canvases:write)".into());
        assert_eq!(scope_err.error_code(), Some("missing_scope"));
        assert!(scope_err.is_missing_scope());
        assert!(scope_err.is_canvas_unavailable());
        assert!(scope_err.should_fallback_canvas_to_file());
    }
}
