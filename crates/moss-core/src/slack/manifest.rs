//! Pre-filled Slack App Manifest generator for `cc-moss slack manifest`.
//!
//! Enforces Slack's manifest invariants:
//! - `display_information.name` <= 35 characters
//! - `features.bot_user.display_name` strictly ASCII (`"Moss"`) so Slack can
//!   derive `@username` without failing
//! - `features.app_home.messages_tab_enabled = true` and
//!   `messages_tab_read_only_enabled = false` so users can DM Moss
//! - `features.agent_view` (Slack's modern Agentic App experience with unified Messages tab)
//! - `settings.socket_mode_enabled = true`, `interactivity.is_enabled = true`,
//!   `is_mcp_enabled = false`, `token_rotation_enabled = false`, `org_deploy_enabled = false`

use serde_json::{json, Value};

/// Structured Slack App Manifest JSON value.
pub fn manifest_value() -> Value {
    json!({
        "display_information": {
            "name": "cc-moss",
            "description": "Local Moss assistant bridge for cc-moss via Socket Mode."
        },
        "features": {
            "app_home": {
                "home_tab_enabled": true,
                "messages_tab_enabled": true,
                "messages_tab_read_only_enabled": false,
                "agent_tasks_enabled": false
            },
            "agent_view": {
                "agent_description": "Local Moss assistant for cc-moss.",
                "suggested_prompts": []
            },
            "bot_user": {
                "display_name": "Moss",
                "always_online": true
            }
        },
        "oauth_config": {
            "pkce_enabled": false,
            "scopes": {
                "bot": [
                    "app_mentions:read",
                    "assistant:write",
                    "canvases:write",
                    "channels:history",
                    "channels:read",
                    "chat:write",
                    "files:read",
                    "files:write",
                    "groups:history",
                    "groups:read",
                    "im:history",
                    "im:read",
                    "im:write",
                    "mpim:history",
                    "mpim:read",
                    "reactions:read",
                    "reactions:write",
                    "users:read"
                ]
            }
        },
        "settings": {
            "app_level_token_rotation_enabled": false,
            "event_subscriptions": {
                "bot_events": [
                    "agent_session_stopped",
                    "app_home_opened",
                    "app_mention",
                    "assistant_thread_context_changed",
                    "assistant_thread_started",
                    "message.channels",
                    "message.groups",
                    "message.im",
                    "message.mpim",
                    "reaction_added"
                ]
            },
            "interactivity": {
                "is_enabled": true
            },
            "is_mcp_enabled": false,
            "org_deploy_enabled": false,
            "socket_mode_enabled": true,
            "token_rotation_enabled": false
        }
    })
}

/// Pretty-printed Slack App Manifest JSON ready to paste into `api.slack.com/apps`.
pub fn manifest_json() -> String {
    serde_json::to_string_pretty(&manifest_value()).expect("static manifest JSON is serializable")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_satisfies_slack_invariants() {
        let v = manifest_value();
        let name = v["display_information"]["name"].as_str().unwrap();
        assert!(name.len() <= 35, "name too long: {name}");

        let display_name = v["features"]["bot_user"]["display_name"].as_str().unwrap();
        assert_eq!(display_name, "Moss");
        assert!(display_name.is_ascii());

        assert_eq!(v["features"]["app_home"]["home_tab_enabled"], true);
        assert_eq!(v["features"]["app_home"]["messages_tab_enabled"], true);
        assert_eq!(
            v["features"]["app_home"]["messages_tab_read_only_enabled"],
            false
        );
        assert_eq!(v["features"]["app_home"]["agent_tasks_enabled"], false);
        assert!(
            v["features"].get("assistant_view").is_none(),
            "legacy assistant_view must be replaced by agent_view"
        );
        assert_eq!(
            v["features"]["agent_view"]["agent_description"],
            "Local Moss assistant for cc-moss."
        );
        assert_eq!(v["oauth_config"]["pkce_enabled"], false);
        assert_eq!(v["settings"]["socket_mode_enabled"], true);
        assert_eq!(v["settings"]["interactivity"]["is_enabled"], true);
        assert_eq!(v["settings"]["is_mcp_enabled"], false);
        assert_eq!(v["settings"]["token_rotation_enabled"], false);
        assert_eq!(v["settings"]["app_level_token_rotation_enabled"], false);
        assert_eq!(v["settings"]["org_deploy_enabled"], false);

        let events: Vec<&str> = v["settings"]["event_subscriptions"]["bot_events"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        for required in [
            "agent_session_stopped",
            "app_home_opened",
            "app_mention",
            "message.im",
            "message.channels",
            "message.groups",
            "assistant_thread_started",
            "assistant_thread_context_changed",
            "reaction_added",
        ] {
            assert!(events.contains(&required), "missing event {required}");
        }

        let scopes: Vec<&str> = v["oauth_config"]["scopes"]["bot"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert_eq!(scopes.len(), 18, "expected 18 bot scopes: {scopes:?}");
        assert!(
            scopes.windows(2).all(|w| w[0] < w[1]),
            "bot scopes must be sorted alphabetically without duplicates: {scopes:?}"
        );
        for required in [
            "app_mentions:read",
            "assistant:write",
            "canvases:write",
            "channels:history",
            "channels:read",
            "chat:write",
            "files:read",
            "files:write",
            "groups:history",
            "groups:read",
            "im:history",
            "im:read",
            "im:write",
            "mpim:history",
            "mpim:read",
            "reactions:read",
            "reactions:write",
            "users:read",
        ] {
            assert!(scopes.contains(&required), "missing bot scope {required}");
        }

        let rendered = manifest_json();
        let reparsed: Value = serde_json::from_str(&rendered).unwrap();
        assert_eq!(reparsed, v);
    }
}
