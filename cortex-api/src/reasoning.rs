//! Reasoning effort, translated between the two sides of the API. The harness picks a level from the
//! `reasoning_efforts` menu in the model entry and sends it on each request; llama-server bounds
//! thinking only by a token budget, and the Qwen template ignores the level. Each configured level
//! maps to a budget, which is what llama-server receives.

use serde_json::{Value, json};

/// Levels the harness can send. `none` is one of them. llama-server turns thinking off when that
/// string arrives, so the translator removes it after applying a budget.
const LEVELS: [&str; 7] = ["none", "minimal", "low", "medium", "high", "xhigh", "max"];

/// Menu the model entry returns on every backend. Messages omits `none` and `minimal` because the
/// harness does not send those strings on that route.
pub fn effort_menu(api_backend: &str, default: &str) -> Value {
    let messages = api_backend == "messages";
    let visible: Vec<&str> = LEVELS
        .into_iter()
        .filter(|level| !(messages && (*level == "none" || *level == "minimal")))
        .collect();
    let default = if visible.contains(&default) {
        default
    } else {
        "medium"
    };
    Value::Array(
        visible
            .into_iter()
            .map(|level| json!({"value": level, "default": level == default}))
            .collect(),
    )
}

/// How `cortex-api` translates the harness reasoning effort for `llama-server`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ReasoningMode {
    /// Qwen3.5 compatibility: every level maps to a positive token budget and effort strings are
    /// stripped so `llama-server` never disables thinking via `"none"`.
    #[default]
    BudgetOnly,
    /// Qwen3.8 native mode: `"none"` disables thinking (`chat_template_kwargs.enable_thinking=false`
    /// and `reasoning_budget_tokens=0`); higher levels forward the mapped template `reasoning_effort`
    /// (`low` | `medium` | `high`) AND apply the configured token budget as a safety ceiling.
    NativeAndBudget,
}

impl ReasoningMode {
    pub fn parse(value: &str) -> Result<Self, String> {
        match value.trim().to_ascii_lowercase().as_str() {
            "budget" | "budget_only" => Ok(Self::BudgetOnly),
            "native" | "native_and_budget" => Ok(Self::NativeAndBudget),
            other => Err(format!(
                "reasoning mode `{other}` is not one of budget, native"
            )),
        }
    }
}

/// Applies a budget for the level, then removes the level string. With no table, the built-in
/// map is used so an advertised level is never forwarded without a budget.
#[cfg(test)]
pub fn translate(path: &str, payload: &mut Value, budgets: Option<&ReasoningBudgets>) {
    translate_with_mode(path, payload, budgets, ReasoningMode::BudgetOnly);
}

/// Translates the harness reasoning effort using the configured [`ReasoningMode`].
pub fn translate_with_mode(
    path: &str,
    payload: &mut Value,
    budgets: Option<&ReasoningBudgets>,
    mode: ReasoningMode,
) {
    match budgets {
        Some(budgets) => finish(path, payload, budgets, mode),
        None => finish(path, payload, &ReasoningBudgets::builtin_for(mode), mode),
    }
}

fn finish(path: &str, payload: &mut Value, budgets: &ReasoningBudgets, mode: ReasoningMode) {
    budgets.apply_with_mode(path, payload, mode);
    strip_level(path, payload);
}

fn map_native_effort(level: &str) -> Option<&'static str> {
    match level {
        "minimal" | "low" => Some("low"),
        "medium" => Some("medium"),
        "high" | "xhigh" | "max" => Some("high"),
        _ => None,
    }
}

fn set_template_kwarg(object: &mut serde_json::Map<String, Value>, key: &str, val: Value) {
    let entry = object
        .entry("chat_template_kwargs".to_owned())
        .or_insert_with(|| json!({}));
    if !entry.is_object() {
        *entry = json!({});
    }
    if let Some(kwargs) = entry.as_object_mut() {
        kwargs.insert(key.to_owned(), val);
    }
}

fn strip_level(path: &str, payload: &mut Value) {
    let Some(object) = payload.as_object_mut() else {
        return;
    };
    if path.ends_with("/messages") {
        if let Some(config) = object
            .get_mut("output_config")
            .and_then(Value::as_object_mut)
        {
            config.remove("effort");
        }
        return;
    }
    if path.ends_with("/responses") {
        if let Some(reasoning) = object.get_mut("reasoning").and_then(Value::as_object_mut) {
            reasoning.remove("effort");
        }
        if object
            .get("reasoning")
            .and_then(Value::as_object)
            .is_some_and(|reasoning| reasoning.is_empty())
        {
            object.remove("reasoning");
        }
        return;
    }
    object.remove("reasoning_effort");
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReasoningBudgets {
    /// Menu order, as configured.
    levels: Vec<(String, u32)>,
    default: String,
}

impl ReasoningBudgets {
    /// `spec` is `level=tokens,...` (for example `low=2048,medium=8192,high=16384`); `default`
    /// names one of its levels.
    pub fn parse(spec: &str, default: &str) -> Result<Self, String> {
        Self::parse_with_mode(spec, default, ReasoningMode::BudgetOnly)
    }

    /// Parses a budget spec for the given [`ReasoningMode`]. In [`ReasoningMode::NativeAndBudget`],
    /// `none=0` is accepted so `"none"` disables thinking cleanly.
    pub fn parse_with_mode(spec: &str, default: &str, mode: ReasoningMode) -> Result<Self, String> {
        let mut levels: Vec<(String, u32)> = Vec::new();
        for entry in spec
            .split(',')
            .map(str::trim)
            .filter(|entry| !entry.is_empty())
        {
            let (level, tokens) = entry
                .split_once('=')
                .ok_or_else(|| format!("reasoning budget `{entry}` is not level=tokens"))?;
            let level = level.trim();
            if !LEVELS.contains(&level) {
                return Err(format!(
                    "reasoning level `{level}` is not one of {}",
                    LEVELS.join(", ")
                ));
            }
            if levels.iter().any(|(known, _)| known == level) {
                return Err(format!("reasoning level `{level}` is listed twice"));
            }
            let allow_zero = mode == ReasoningMode::NativeAndBudget && level == "none";
            let tokens: u32 = tokens
                .trim()
                .parse()
                .ok()
                .filter(|tokens| *tokens > 0 || allow_zero)
                .ok_or_else(|| {
                    format!("reasoning budget for `{level}` is not a positive integer")
                })?;
            levels.push((level.to_owned(), tokens));
        }
        if levels.is_empty() {
            return Err("reasoning budgets name no level".to_owned());
        }
        if !levels.iter().any(|(level, _)| level == default) {
            return Err(format!(
                "default reasoning level `{default}` is not among the budgets"
            ));
        }
        Ok(Self {
            levels,
            default: default.to_owned(),
        })
    }

    /// Budgets used when the process has no `CORTEX_API_REASONING_BUDGETS`. The client does not
    /// read these numbers. `none` is positive because llama.cpp closes the think block at 0.
    pub fn builtin() -> Self {
        Self::builtin_for(ReasoningMode::BudgetOnly)
    }

    pub fn builtin_for(mode: ReasoningMode) -> Self {
        match mode {
            ReasoningMode::BudgetOnly => Self::parse_with_mode(
                "none=1024,minimal=2048,low=4096,medium=8192,high=16384,xhigh=32768,max=65536",
                "medium",
                mode,
            )
            .expect("builtin reasoning budgets"),
            ReasoningMode::NativeAndBudget => Self::parse_with_mode(
                "none=0,minimal=1024,low=2048,medium=6144,high=12288,xhigh=16384,max=24576",
                "medium",
                mode,
            )
            .expect("builtin native reasoning budgets"),
        }
    }

    pub fn covers_menu(&self) -> bool {
        LEVELS.iter().all(|level| self.budget(level).is_some())
    }

    fn budget(&self, level: &str) -> Option<u32> {
        self.levels
            .iter()
            .find(|(known, _)| known == level)
            .map(|(_, tokens)| *tokens)
    }

    /// The menu for the model entry, in the shape the harness parses: one option per level, the
    /// default marked, so the harness sends a level on every main turn.
    ///
    /// `minimal` is dropped on the messages backend. The harness never writes that level there
    /// (`ReasoningEffort::to_messages_api`), so offering it would select a budget that is not sent.
    pub fn menu_for(&self, api_backend: &str) -> Value {
        let messages = api_backend == "messages";
        Value::Array(
            self.levels
                .iter()
                .filter(|(level, _)| !(messages && level == "minimal"))
                .map(|(level, _)| json!({"value": level, "default": *level == self.default}))
                .collect(),
        )
    }

    /// `minimal` on the messages backend is refused at startup. See [`menu_for`](Self::menu_for).
    pub fn rejected_on_messages(&self) -> bool {
        self.levels.iter().any(|(level, _)| level == "minimal")
    }

    /// Sets llama-server's budget on a request. A configured level gets its budget. Chat and
    /// responses requests with no level get the default, which bounds compaction and titles.
    /// A messages request with no effort is left unchanged: the harness omits both `none` and
    /// `minimal` on that route, so a missing effort is not a request for the default.
    pub fn apply(&self, path: &str, payload: &mut Value) {
        self.apply_with_mode(path, payload, ReasoningMode::BudgetOnly);
    }

    pub fn apply_with_mode(&self, path: &str, payload: &mut Value, mode: ReasoningMode) {
        let Some(object) = payload.as_object_mut() else {
            return;
        };
        let messages = path.ends_with("/messages");
        let level = if messages {
            object
                .get("output_config")
                .and_then(|config| config.get("effort"))
        } else if path.ends_with("/responses") {
            object
                .get("reasoning")
                .and_then(|reasoning| reasoning.get("effort"))
        } else {
            object.get("reasoning_effort")
        }
        .and_then(Value::as_str)
        .map(str::to_owned);
        // On messages, no effort string means the harness sent none or minimal, or a side call
        // that did not choose a level. Enabling thinking here would turn an explicit off into
        // the default budget. Chat and responses still carry those levels as strings.
        if messages && level.is_none() {
            let adaptive = object
                .get("thinking")
                .and_then(|thinking| thinking.get("type"))
                .and_then(Value::as_str)
                == Some("adaptive");
            if !adaptive {
                return;
            }
        }
        let effective = level.as_deref().unwrap_or(self.default.as_str());
        if mode == ReasoningMode::NativeAndBudget && effective == "none" {
            if messages {
                object.insert("thinking".to_owned(), json!({"type": "disabled"}));
            } else {
                set_template_kwarg(object, "enable_thinking", json!(false));
                object.insert("reasoning_budget_tokens".to_owned(), json!(0));
            }
            return;
        }
        let Some(budget) = self.budget(effective) else {
            return;
        };
        // llama-server reads a messages request's budget only from Anthropic's enabled thinking;
        // chat and responses requests carry its own field.
        if messages {
            object.insert(
                "thinking".to_owned(),
                json!({"type": "enabled", "budget_tokens": budget}),
            );
        } else {
            if mode == ReasoningMode::NativeAndBudget
                && let Some(mapped) = map_native_effort(effective)
            {
                set_template_kwarg(object, "reasoning_effort", json!(mapped));
            }
            object.insert("reasoning_budget_tokens".to_owned(), json!(budget));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn budgets() -> ReasoningBudgets {
        ReasoningBudgets::parse("low=2048, medium=8192,high=16384", "medium").expect("parse")
    }

    #[test]
    fn parse_rejects_bad_specs() {
        for (spec, default) in [
            ("", "medium"),
            ("medium", "medium"),
            ("medium=0", "medium"),
            ("medium=lots", "medium"),
            ("huge=100", "huge"),
            ("low=1,low=2", "low"),
            ("low=2048", "medium"),
        ] {
            assert!(
                ReasoningBudgets::parse(spec, default).is_err(),
                "{spec} / {default}"
            );
        }
    }

    #[test]
    fn menu_lists_levels_in_order_with_the_default_marked() {
        assert_eq!(
            budgets().menu_for("chat_completions"),
            json!([
                {"value": "low", "default": false},
                {"value": "medium", "default": true},
                {"value": "high", "default": false},
            ])
        );
    }

    #[test]
    fn messages_menu_drops_minimal_and_startup_rejects_it() {
        let with_minimal = ReasoningBudgets::parse("minimal=512,low=2048", "low").expect("parse");
        assert!(with_minimal.rejected_on_messages());
        assert_eq!(
            with_minimal.menu_for("messages"),
            json!([{"value": "low", "default": true}])
        );
        assert!(!budgets().rejected_on_messages());
    }

    #[test]
    fn chat_level_maps_to_its_budget() {
        let mut payload = json!({"reasoning_effort": "high", "messages": []});
        budgets().apply("/v1/chat/completions", &mut payload);
        assert_eq!(payload["reasoning_budget_tokens"], 16384);
        assert_eq!(payload["reasoning_effort"], "high");
    }

    #[test]
    fn responses_level_maps_to_its_budget() {
        let mut payload = json!({"reasoning": {"effort": "low"}, "input": []});
        budgets().apply("/v1/responses", &mut payload);
        assert_eq!(payload["reasoning_budget_tokens"], 2048);
    }

    #[test]
    fn messages_without_an_effort_stay_unchanged() {
        // What build_messages_request emits for ReasoningEffort::None and ::Minimal:
        // to_messages_api returns None, so neither output_config nor thinking is set.
        for payload in [
            json!({"model": "m", "max_tokens": 0, "messages": [{"role": "user", "content": "Hello"}]}),
            json!({
                "model": "m",
                "messages": [{"role": "user", "content": "Hello"}],
                "output_config": {"format": {"type": "json_schema", "schema": {}}},
            }),
        ] {
            let mut body = payload.clone();
            budgets().apply("/v1/messages", &mut body);
            assert_eq!(body, payload);
        }
    }

    #[test]
    fn messages_level_becomes_enabled_thinking_with_its_budget() {
        let mut payload = json!({
            "output_config": {"effort": "high"},
            "thinking": {"type": "adaptive", "display": "summarized"},
            "messages": [],
        });
        budgets().apply("/v1/messages", &mut payload);
        assert_eq!(
            payload["thinking"],
            json!({"type": "enabled", "budget_tokens": 16384})
        );
        assert!(payload.get("reasoning_budget_tokens").is_none());
    }

    #[test]
    fn a_request_without_a_level_gets_the_default_budget() {
        let mut payload = json!({"messages": []});
        budgets().apply("/v1/chat/completions", &mut payload);
        assert_eq!(payload["reasoning_budget_tokens"], 8192);
    }

    #[test]
    fn an_unconfigured_level_is_not_forwarded() {
        let mut payload = json!({"reasoning_effort": "xhigh", "messages": []});
        translate("/v1/chat/completions", &mut payload, Some(&budgets()));
        assert_eq!(payload, json!({"messages": []}));
    }

    #[test]
    fn none_is_a_budget_and_translate_removes_the_string() {
        let budgets = ReasoningBudgets::parse("none=2048,medium=8192", "medium").expect("parse");
        let mut payload = json!({"reasoning_effort": "none", "messages": []});
        translate("/v1/chat/completions", &mut payload, Some(&budgets));
        assert_eq!(payload["reasoning_budget_tokens"], 2048);
        assert!(payload.get("reasoning_effort").is_none());

        let mut bare = json!({"reasoning_effort": "none", "messages": []});
        translate("/v1/chat/completions", &mut bare, None);
        assert_eq!(bare["reasoning_budget_tokens"], 1024);
        assert!(bare.get("reasoning_effort").is_none());

        let mut low = json!({"reasoning_effort": "low", "messages": []});
        translate("/v1/chat/completions", &mut low, None);
        assert_eq!(low["reasoning_budget_tokens"], 4096);
        assert!(low.get("reasoning_effort").is_none());
    }

    #[test]
    fn messages_effort_becomes_enabled_thinking_and_drops_the_string() {
        let mut payload = json!({"output_config": {"effort": "high"}, "messages": []});
        translate("/v1/messages", &mut payload, None);
        assert_eq!(
            payload["thinking"],
            json!({"type": "enabled", "budget_tokens": 16384})
        );
        assert!(payload["output_config"].get("effort").is_none());

        let untouched = json!({"messages": [{"role": "user", "content": "Hello"}]});
        let mut body = untouched.clone();
        translate("/v1/messages", &mut body, None);
        assert_eq!(body, untouched);
    }

    #[test]
    fn adaptive_messages_thinking_gets_the_default_budget() {
        let mut payload = json!({"thinking": {"type": "adaptive"}, "messages": []});
        translate("/v1/messages", &mut payload, None);
        assert_eq!(
            payload["thinking"],
            json!({"type": "enabled", "budget_tokens": 8192})
        );
    }

    #[test]
    fn a_partial_budget_spec_does_not_cover_the_menu() {
        assert!(!budgets().covers_menu());
        assert!(ReasoningBudgets::builtin().covers_menu());
    }

    #[test]
    fn effort_menu_lists_every_level_and_messages_omits_the_two_it_cannot_send() {
        let chat = effort_menu("chat_completions", "medium");
        let chat = chat.as_array().expect("menu");
        assert_eq!(chat.len(), 7);
        assert_eq!(chat[3], json!({"value": "medium", "default": true}));
        let messages = effort_menu("messages", "none");
        let values: Vec<&str> = messages
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["value"].as_str().unwrap())
            .collect();
        assert!(!values.contains(&"none"));
        assert!(!values.contains(&"minimal"));
        assert_eq!(messages[0]["value"], "low");
        assert_eq!(messages[0]["default"], false);
        assert!(
            messages
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item["default"] == true)
        );
    }

    #[test]
    fn native_mode_disables_thinking_on_none_and_forwards_mapped_effort() {
        let budgets = ReasoningBudgets::builtin_for(ReasoningMode::NativeAndBudget);
        assert!(budgets.covers_menu());
        assert!(
            ReasoningBudgets::parse_with_mode("low=0", "low", ReasoningMode::NativeAndBudget)
                .is_err()
        );

        let mut none = json!({"reasoning_effort": "none", "messages": []});
        translate_with_mode(
            "/v1/chat/completions",
            &mut none,
            Some(&budgets),
            ReasoningMode::NativeAndBudget,
        );
        assert!(none.get("reasoning_effort").is_none());
        assert_eq!(none["chat_template_kwargs"]["enable_thinking"], false);
        assert_eq!(none["reasoning_budget_tokens"], 0);

        let mut xhigh = json!({
            "reasoning_effort": "xhigh",
            "chat_template_kwargs": {"custom": true},
            "messages": []
        });
        translate_with_mode(
            "/v1/chat/completions",
            &mut xhigh,
            Some(&budgets),
            ReasoningMode::NativeAndBudget,
        );
        assert!(xhigh.get("reasoning_effort").is_none());
        assert_eq!(xhigh["chat_template_kwargs"]["reasoning_effort"], "high");
        assert_eq!(xhigh["chat_template_kwargs"]["custom"], true);
        assert_eq!(xhigh["reasoning_budget_tokens"], 16384);

        let mut minimal = json!({"reasoning": {"effort": "minimal"}, "input": []});
        translate_with_mode(
            "/v1/responses",
            &mut minimal,
            Some(&budgets),
            ReasoningMode::NativeAndBudget,
        );
        assert!(minimal.get("reasoning").is_none());
        assert_eq!(minimal["chat_template_kwargs"]["reasoning_effort"], "low");
        assert_eq!(minimal["reasoning_budget_tokens"], 1024);

        let mut messages_none = json!({"output_config": {"effort": "none"}, "messages": []});
        translate_with_mode(
            "/v1/messages",
            &mut messages_none,
            Some(&budgets),
            ReasoningMode::NativeAndBudget,
        );
        assert_eq!(messages_none["thinking"], json!({"type": "disabled"}));
        assert!(messages_none["output_config"].get("effort").is_none());
    }
}
