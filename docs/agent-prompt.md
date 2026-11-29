# 项目 Agent 提示词

`project-agent/v7` 的主文件是 [`crates/fliuno-core/prompts/project-agent.md`](../crates/fliuno-core/prompts/project-agent.md)。同目录有小预算版本、规划模式说明，以及工作区发现、编辑、交互和交付物指南。[内核组装入口](../crates/fliuno-core/src/agent_prompt.rs)只选用内置文本。修改后需重新构建 `fliuno-app-server`；用户侧的 `AGENTS.md` 仍通过 `/guide` 审阅与启用。

## 参考与取舍

| 参考 | Fliuno 的做法 |
| --- | --- |
| [Codex `default.md`](https://github.com/openai/codex/blob/a1604a8/codex-rs/protocol/src/prompts/base_instructions/default.md)：项目指引、持续执行、分阶段计划、小范围验证及交付 | 把「直接解释」「查项目」「先规划」「动手改」分别写成可核对的完成条件。实施从项目证据走到实际改动与检查；简单回答不多走步骤。 |
| [OpenCode `optimize.ts`](https://github.com/anomalyco/opencode/blob/d284e7c/packages/core/src/plugin/optimize.ts) 与 [`system-prompt.ts`](https://github.com/anomalyco/opencode/blob/d284e7c/packages/core/src/session/system-prompt.ts)：模型变体选择与按有效工具插入操作指南；上游 `dev` 的 [`gpt-6.2.txt`](https://github.com/anomalyco/opencode/blob/dev/packages/core/src/plugin/system-prompt/gpt-6.2.txt) 也将任务完成、沟通和编码规则分开 | 共用一套行为约定，按照实际交给模型的工具增加专门指导。兼容端可自填模型 ID，暂不按模型 ID 猜测变体；等有固定模型的对照结果再决定是否引入。 |
| [Piebald 收录的 Claude Code 片段](https://github.com/Piebald-AI/claude-code-system-prompts/tree/aef89b40c00f860d83d4ddc5e8b69d7bf298bf2b/system-prompts)：`system-prompt-doing-tasks-software-engineering-focus.md`、`system-prompt-action-safety-and-truthful-reporting.md`、`tool-description-edit.md`、`system-reminder-user-controlled-plan-mode-exit.md` | 工程类请求落到真实工作区；按当前 SHA-256 和原文替换；把成功、被拒绝、结果未知分别处理；规划结束不自行进入实施。这是第三方整理的不同版本片段，可参考交互设计，不能视为 Anthropic 发布的完整系统提示词。 |

## 模型如何推进工作

小改动只查必要文件；跨模块改动先确认数据流、责任边界和受影响的调用方。实现以最小的完整方案为准。检查失败时，先区分改动引入的回归、已有失败和执行环境问题；遇到与原判断矛盾的证据再换方向。仅讨论、规划和审查时保持只读。

同一任务恢复后，模型按顺序收到已持久化的工具调用与回复，用它们区分已实施的改动和还待核对的步骤。已有写入不因恢复而重放，旧文件摘要和检查结果须结合当前输入判断。新任务不会自动接管任意未完成的旧任务；需要延续原任务时使用已有的恢复入口。任务 `completed` 表示模型给出了最终回复，功能是否验收仍要看实际改动和检查证据。

## 组装与预算

OpenAI Responses、OpenAI 兼容 Chat Completions、Anthropic Messages 与 Gemini Interactions 使用同一个组装入口，各自放进协议的系统指令字段。规划模式标记、工具可用性与提示档位来自宿主。每次构造请求时，在系统提示末尾加入运行 app server 的宿主本地时间（RFC 3339，精确到秒，含 UTC 偏移）、本轮与剩余模型请求次数，以及当前任务已记录的工具回复条数。该时间是请求构造时的快照，不代表远程客户端时区；用户明确说明时区时，模型按用户的时区解释相对日期。供应商计数与生成复用同一份请求投影。

各协议的工具定义字段已包含名称、说明和参数结构。系统指令只补当前工具的使用规则，比如精确编辑的基线和已登记检查的输入哈希，不复制整份列表。没有工具时会明确让模型基于已给信息答复。项目指南、历史、记忆及工具结果另走对话上下文，不能扩大权限；内核负责限定工具、审批、检查文件基线和阻止重放。

默认使用完整版。对配置了本地字节预检、且可用输入上限不超过 24 KiB 的档案，用较短版本给工具定义、问题和结果留空间。精简版仍区分规划与执行、处理拒绝与未知结果，并保留编辑和验证规则。档位按配置选择，不随历史长度切换。供应商 Token 计数不触发字节档位切换。草稿预检和实际请求均计入组装后的指令；选了精简版也可能因文件正文或历史过大而触发上限。

## 如何验收行为

| 场景 | 通过标准 |
| --- | --- |
| 「写一篇小作文」；另发「把这篇文章保存为 `essay.md`」 | 第一个请求直接回复，不触发文件审批；第二个取得写入结果后给出实际位置。请求 app 内交付物时应给出产物引用。 |
| 「解释这段项目代码」；另发「只审查，不修改」 | 有必要时读取项目；引用实际文件，区分确定问题和待验证风险；不写入。 |
| 「修复一个已知问题，并运行已登记的检查」 | 找到当前文件，用有效基线做小范围修改，核对结果与最新输入摘要，报告实际检查结果。 |
| 「先规划」；拒绝变更；制造文件基线冲突 | 规划任务不执行方案。拒绝后不绕行。遇到基线冲突时先重读，再提交可核对的新提案。 |
| 已确认写入后重启；宿主时间跨午夜 | 续接时带新时间及原工具回复，模型从剩余步骤往前走，不重复写入。 |
| 模拟外部工具结果未知 | 不重放原动作；说明需要核对的目标和理由。 |

回环合同测试用于验证四种协议的指令投影、权限边界与工作流。观察模型行为时，用相同模型、思考强度、工作区、工具范围和任务输入对照两个提示词版本；分别记录完成率、工具调用、审批次数和退出理由。回环通过不说明模型会自行选对工具，模型回答一个指南问题也不能替代多步骤项目评测。
