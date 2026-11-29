//! Model request projection shared by the native provider adapters.
//! Only built-in text and host runtime facts enter the system layer.

use std::{borrow::Cow, fmt::Write};

use chrono::{DateTime, FixedOffset, Local, SecondsFormat};
use fliuno_protocol::{DEFAULT_TASK_MODEL_STEPS, Message, Task};

use crate::{Result, ToolEffect, ToolSpec};

/// Version of the behavior contract, independent of the transport protocol.
pub const AGENT_PROMPT_VERSION: &str = "project-agent/v7";

/// The common project agent behavior, before request-specific guidance.
pub fn agent_instructions() -> &'static str {
    include_str!("../prompts/project-agent.md").trim_end()
}

const TOOL_GUIDANCE: &[(&str, &str)] = &[
    (
        "workspace_read_text",
        include_str!("../prompts/workspace.md"),
    ),
    (
        "workspace_find",
        "`workspace_find` searches workspace names or case-sensitive literal text. A match is a location, not the file content. Check truncation before concluding a path is absent.",
    ),
    ("workspace_edit_text", include_str!("../prompts/editing.md")),
    (
        "workspace_patch_text",
        "Use `workspace_patch_text` for a focused unified diff to an existing file, with that file in both headers and its latest `baseSha256`. If the base changed, reread it and preserve intervening edits before proposing a new patch.",
    ),
    (
        "workspace_create_text",
        "Use `workspace_create_text` for a new workspace file only when its parent exists. It cannot overwrite a file. Use the confirmed write path in your reply.",
    ),
    (
        crate::interaction::PLAN,
        include_str!("../prompts/interaction.md"),
    ),
    (
        crate::interaction::ASK,
        "Use `task_ask_user` for one essential clarification; the task will wait for the reply. It is not a substitute for approving a tool call.",
    ),
    ("artifact_create", include_str!("../prompts/artifacts.md")),
];

/// Compose fixed guidance for the selected profile, task mode and effective
/// tool definitions. The definitions themselves are already carried separately.
pub fn agent_instructions_for(task: &Task, tools: &[ToolSpec], compact: bool) -> Cow<'static, str> {
    let base = if compact {
        include_str!("../prompts/project-agent-compact.md").trim_end()
    } else {
        agent_instructions()
    };
    let mut prompt = Cow::Borrowed(base);
    let mut append = |guidance: &str| {
        let prompt = prompt.to_mut();
        prompt.push_str("\n\n");
        prompt.push_str(guidance.trim_end());
    };
    if tools.is_empty() {
        append(
            "This request has no tools. Answer using the supplied context and state any work that requires tools.",
        );
    } else if !compact {
        for (name, guidance) in TOOL_GUIDANCE {
            if tools.iter().any(|tool| tool.name == *name) {
                append(guidance);
            }
        }
        if tools
            .iter()
            .any(|tool| matches!(tool.effect, ToolEffect::ProcessExecution))
        {
            append(include_str!("../prompts/project-checks.md"));
        }
    }
    if task
        .context
        .as_ref()
        .is_some_and(|context| context.options.plan_only)
    {
        append(include_str!("../prompts/planning-mode.md"));
    }
    prompt
}

/// The shared split between system instructions and conversational history.
/// Build once per outgoing attempt and reuse it for counting and generation.
pub struct ModelRequestPrompt {
    pub instructions: String,
    pub history: Option<String>,
}

pub fn model_request_prompt(
    task: &Task,
    tools: &[ToolSpec],
    compact: bool,
) -> Result<ModelRequestPrompt> {
    model_request_prompt_at(task, tools, compact, Local::now().fixed_offset())
}

fn model_request_prompt_at(
    task: &Task,
    tools: &[ToolSpec],
    compact: bool,
    local: DateTime<FixedOffset>,
) -> Result<ModelRequestPrompt> {
    let mut instructions = agent_instructions_for(task, tools, compact).into_owned();
    // Drafts have not started attempt 1 yet. Prepared tasks already include the
    // current attempt, including previously spent attempts across recovery.
    let attempt = task.model_steps.max(1);
    let limit = task.max_model_steps.unwrap_or(DEFAULT_TASK_MODEL_STEPS);
    let remaining = crate::task::remaining_model_steps(task.max_model_steps, attempt);
    let replies = task
        .messages
        .iter()
        .filter(|message| matches!(message, Message::ToolResult { .. }))
        .count();
    // Counts cannot promote user text, receipt values, or tool descriptions to
    // system authority. The original receipts remain in conversation order.
    let time = local.to_rfc3339_opts(SecondsFormat::Secs, false);
    let _ = write!(
        instructions,
        "\n\nHost local time: {time}. Model attempt {attempt:02}/{limit:02}; further attempts: {remaining:02}; recorded tool replies in this task: {replies:02}."
    );
    Ok(ModelRequestPrompt {
        instructions,
        history: crate::task_context_prompt(task)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DemoProvider, Kernel, PreparedModelStep};
    use fliuno_protocol::{ApprovalDecision, TaskStatus};

    #[test]
    fn a_reopened_task_projects_the_new_clock_and_the_original_recorded_reply() {
        let directory = std::env::temp_dir().join(crate::new_id("prompt-resume"));
        std::fs::create_dir(&directory).unwrap();
        let database = directory.join("kernel.db");
        let mut kernel = Kernel::open(&database, Box::new(DemoProvider)).unwrap();
        let workspace = kernel.open_workspace(directory.to_str().unwrap()).unwrap();
        let session = kernel.create_session(&workspace.id).unwrap();
        let task = kernel.start_task(&session.id, "Create a report").unwrap();
        let approval = task.pending_approval.as_ref().unwrap();
        // Commit a real artifact, then simulate exiting before another model attempt.
        let after_write = kernel
            .resolve_approval(&task.id, &approval.id, ApprovalDecision::AllowOnce)
            .unwrap();
        assert_eq!(after_write.status, TaskStatus::Running);
        let records = kernel.list_artifacts(&task.id).unwrap();
        assert_eq!(records.len(), 1);
        let early = DateTime::parse_from_rfc3339("2026-11-29T23:59:59+08:00").unwrap();
        let before = model_request_prompt_at(&task, &[], false, early).unwrap();
        assert!(before.instructions.contains("2026-11-29T23:59:59+08:00"));
        assert!(before.instructions.contains(
            "Model attempt 01/08; further attempts: 07; recorded tool replies in this task: 00."
        ));
        drop(kernel);

        let mut kernel = Kernel::open(&database, Box::new(DemoProvider)).unwrap();
        assert_eq!(
            kernel.get_task(&task.id).unwrap().status,
            TaskStatus::Interrupted
        );
        kernel.prepare_resume_task(&task.id, false).unwrap();
        let PreparedModelStep::Ready {
            task: resumed,
            tools,
        } = kernel.prepare_model_step(&task.id).unwrap()
        else {
            panic!("the committed tool result allows a safe model resumption");
        };
        let late = DateTime::parse_from_rfc3339("2026-11-30T00:00:00+08:00").unwrap();
        let prompt = model_request_prompt_at(&resumed, &tools, false, late).unwrap();
        assert!(prompt.instructions.contains("2026-11-30T00:00:00+08:00"));
        assert!(prompt.instructions.contains(
            "Model attempt 02/08; further attempts: 06; recorded tool replies in this task: 01."
        ));
        assert!(
            matches!(resumed.messages.last(), Some(Message::ToolResult { output, .. }) if output["artifactId"] == records[0].id)
        );
        assert!(!prompt.instructions.contains(&records[0].id));
        assert_eq!(kernel.list_artifacts(&task.id).unwrap().len(), 1);
        drop(kernel);
        std::fs::remove_dir_all(directory).unwrap();
    }
}
