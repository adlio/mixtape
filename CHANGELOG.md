# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Fixed

- The process tools could report a process as completed while leaving out the end of its output. They now wait up to a second for the rest of the output of a process that has ended.

## [0.7.0] - 2026-12-25

This release fixes security problems that are present in 0.6.0 and earlier, so we recommend that everyone upgrades. Several fixes change defaults or public types. Read "Breaking changes" first: some of them change what an application does without a compiler error.

### Breaking changes

#### Agents, models and permissions

- A run stops with the new `AgentError::MaxModelCallsExceeded` after 200 model calls, so that an agent can't call tools forever. Change the limit with `AgentBuilder::with_max_model_calls`. The conversation is kept, and the next run can continue it.
- The default output limit is 32,000 tokens, or the model's own limit if that is lower, up from 4,096. Bedrock reserves this amount from your token quota when a request starts, so accounts with a low quota may want to set `with_max_tokens`.
- Dates in the public API are `jiff::Timestamp` instead of `chrono::DateTime<Utc>`, because `chrono` is no longer maintained. This affects `Session`, `SessionMessage`, `SessionSummary`, `SessionInfo`, `Grant` and `AgentEvent::SessionResumed`. Saved sessions and permission grants still load.
- `FileGrantStore` saves only grants with `Scope::Persistent` and ignores session grants already in its file. Version 0.6.0 labelled every approval from a prompt as a session grant, so users are asked again for those tools. Use the new `ToolCallAuthorizer::save_grant` to store a persistent grant; `grant_tool`, `grant_params` and `grant_params_hash` create session grants. A scope passed to `Agent::grant_tool_permission` or `Agent::grant_params_permission` is now kept.
- `ThinkingConfig` has a new `Adaptive` variant in both crates, the SDK's `StopReason` has three new variants, and `MessageCreateParams` has a new `output_config` field. `BedrockModelDescriptor` has a new `endpoint` field. Exhaustive matches and struct literals need updating.
- The CLI's `PermissionRequest` has a new `params` field with the full parameters. Custom prompters should show it, because `formatted_display` can leave parameters out.
- The Anthropic client doesn't follow redirects, which would send the API key to another host. If you set a custom API address that redirects, use the final address instead.

#### MCP

- Tools from an MCP config file get their server's name as a prefix, such as `github_search`, as tools from `with_mcp_server` already did. Before, a server could offer a tool under the name of one you had already trusted. Update grants and prompts that use the old names. In a prefix made from a server's name, characters that model providers reject become underscores.
- MCP servers started as local programs no longer inherit all environment variables, which could include API keys. They get basic ones such as `PATH` and `HOME`. Pass others with `.env()`, or with `"env": {"NAME": "${NAME}"}` in a config file.
- MCP over HTTP follows only same-origin 307 and 308 redirects, so configured headers are not sent to another host. JSON responses larger than 16 MiB are rejected.
- MCP over HTTPS trusts the system's CA certificates instead of a bundled set. Minimal containers need a CA certificate package.

#### Tools

- `edit_block` replaces only an exact match by default. If there is none, the error shows the most similar text. Fuzzy matching must be enabled in each call, and `fuzzy_threshold` is at least 0.7. Before, an edit could replace text that differed from the text in the approval prompt.
- `FetchTool::new` reaches only public internet addresses and ignores proxy settings. Use the new `FetchTool::unrestricted` to fetch from local servers or through a proxy. Both reject pages over 10 MiB.
- `UseAwsInput` no longer has `profile_name`, which was ignored. Set the profile with `UseAwsToolBuilder::profile`. The AWS tool doesn't follow redirects.
- The file tools reject broken symlinks, and `..` after a directory that does not exist.
- `sqlite::read_only_tools()` can no longer create files. Its `sqlite_open_database` opens only existing databases, and `sqlite_backup` moved to `mutative_tools()`. `all_tools()` still has both.
- `sqlite_read_query` refuses pragmas that change a setting, and any other pragma that does more than report information.
- The configured SQLite schema tool checks table permissions, which it ignored before. Creating, altering or dropping a table, view, index or trigger needs write permission, and copying or renaming a table also needs read permission. While any table is restricted, `CREATE VIRTUAL TABLE`, `DROP INDEX` and `DROP TRIGGER` are refused.
- When some SQLite tables may not be read, their columns are hidden too. `sqlite_schema`, other internal tables, and pragmas that report on every table are refused, unless an allow list names the table. With a deny list, add `ListTablesTool` if agents should see table names.
- SQLite tools match a database name against whole parts of a path, and refuse a name that fits more than one open database.

#### Server

- `MixtapeRouter::new` takes a function that creates an agent, and calls it once for each `thread_id`. `MixtapeRouter::from_arc` is removed. The server keeps up to 1,000 threads; change that with `max_threads`. A second message to a thread that is still running gets status 409.
- Interrupt responses need the `thread_id` of the run. `tool_name` and `params_hash` are no longer read, because the server uses the pending call's own values. `ServerError` has new `Conflict` and `Unavailable` variants.
- `mixtape-server` stops a run when its client disconnects. Before, the agent kept calling tools, so a client could leave a run going in the background. A client that reads slowly no longer misses events.

### Security

- The CLI approval prompt names the tool and shows every parameter in full, with control characters escaped. Before, it relied on output printed above it, which could belong to another call, shorten parameters or be overwritten by them.
- Update compatible dependencies to releases that fix known RustSec advisories, and raise the minimum `serde_json` (1.0.157) and `url` (2.5.9) versions. `rusqlite` 0.44 bundles a SQLite release that fixes CVE-2026-119375.
- An approval response can store a grant only for the tool call that is waiting. A grant for another tool or other parameters now denies the call and is not saved.
- `FileGrantStore` no longer writes session approvals to its file, where they stayed valid after a restart.
- On Unix, only the owner can read the grants file and the CLI's session database. Existing files are changed when they are next written or opened.
- The fetch tool refuses loopback, private, link-local and other non-public addresses, including after name resolution and redirects. Before, a prompt could make it read local services or cloud metadata.
- The AWS tool checks the service and region it gets from the model. A crafted value could send a signed request, with its session token, to a host outside AWS.
- The fetch tool rejects pages over 10 MiB and pages with elements nested more than 512 deep. A small page with thousands of nested elements could overflow the stack and end the whole process.
- Upgrade `rmcp` from 0.11 to 3.17, fixing RUSTSEC-2026-0462 and RUSTSEC-2026-0189.
- Table permissions on the SQLite tools could be bypassed. A restricted table is now found wherever a statement uses it, including subqueries in the `SELECT` list and `ORDER BY`, and however its name is written (`Secrets`, `"secrets"`, `main.secrets`). Bulk insert no longer runs SQL placed in a table or column name.
- `sqlite_read_query` rejects every statement that would modify the database. It used to run `WITH ... DELETE`, `UPDATE` and `INSERT`, and pragmas that change the database or the connection, such as `PRAGMA user_version = 3` and `PRAGMA foreign_keys = OFF`. Only pragmas that report information are allowed now.
- `sqlite_backup` no longer runs SQL placed in the backup path.
- SQLite tools locked to a database such as `app.db` can no longer use another open database whose name ends the same way, such as `other_app.db`.
- The file tools no longer create, overwrite or move files outside their base directory. `validate_path` accepted `..` after a directory that did not exist, and symlinks whose target did not exist; it now rejects both. 0.6.0 and earlier are affected.
- `mixtape-server` gives each thread its own agent. Before, all clients shared one conversation, saw each other's events and tool output, and could approve each other's tool calls. An approval for one tool could also be stored for another. The endpoints still have no authentication, which the docs now say, and the example listens only on localhost.

### Added

- Claude Opus 4.7, 4.8, 5, 5.5 and 5.6, Sonnet 5, 5.5 and 5.6, Haiku 5.5, and Fable 5, 5.1 and 5.2 as typed models for both the Anthropic API and Bedrock.
- Bedrock catalog entries for Claude Opus 5.6, Opus 4.6, Sonnet 5.6, Sonnet 5.5, Haiku 5.5 and Fable 5.2, GPT-6.2 Astra and Sol, GPT-6.1 Sol and Terra, GPT-6 Sol and Luna, Grok 4.7, Kimi K3.1, and GLM 5.3 and 5.4. The Responses adapter accepts the new GPT and Kimi models.
- Models limited to approved organizations: Claude Mythos 5.1 and 5.2 as typed models for both providers, Claude Mythos 5 for the Anthropic API only, and Bedrock catalog entries for GPT-6.2, GPT-6 and GPT-5.6 Cyber and the Daybreak Blue versions of GPT-6 Sol, GPT-6 Luna and GPT-5.6 Sol.
- GPT-6.3 Astra in the Bedrock catalog and the Responses adapter.
- Gemma 4 31B, 26B-A4B and E2B through `BedrockChatCompletionsProvider`, which calls Bedrock's Mantle endpoint for them. This needs the `bedrock-mantle:CreateInference` permission. `BedrockModelDescriptor` has a new `endpoint` field.
- `AnthropicProvider::with_adaptive_thinking`, `with_disabled_thinking` and `with_thinking_effort`, and `ThinkingConfig::Adaptive`. The Anthropic SDK gains `OutputConfig`, `ThinkingDisplay` and an `effort` builder method.
- `ModelProvider::binds_thinking_to_history`. When a conversation manager drops old messages, the agent now removes thinking blocks from the rest for Claude models that reject thinking whose history changed.
- `ca.` inference-profile IDs on Bedrock.

### Changed

- The fetch tool extracts articles with `dom_smoothie` instead of the unmaintained `readability-rust`. Page titles now come from the page's title metadata, where some came from a heading before, and the extracted text can differ slightly.
- The CLI escapes terminal control sequences in tool calls, tool results and model responses, except for colors and styles. The approval prompt denies the call when its input is closed.
- Claude Opus 4.6 and Sonnet 4.6 report their 1M-token context window instead of 200K.
- Bedrock validation covers every catalogued Claude model. It now allows adaptive thinking and effort on Opus 4.8, `xhigh` and `max` effort on every model that has them, and JSON schema output on every Claude model whose card lists it. It rejects sampling parameters and assistant prefill on the models that no longer take them, and `xhigh` effort on Opus 4.6.
- Kimi K3 accepts all six documented reasoning effort levels.

### Deprecated

- Models that a provider has retired: Claude 3.7 Sonnet, Opus 4, Sonnet 4, Opus 4.1 and Sonnet 4.5, Command R+, Llama 3.1 405B, all Llama 3.2 models, and Nova Premier. Opus 4.1 and Sonnet 4.5 still work on Bedrock until 2027-01-08 and 2027-04-08.

### Removed

- Claude Sonnet 4 from the Bedrock catalog, because Bedrock no longer serves it.

### Fixed

- Streaming from the Anthropic API keeps signed thinking blocks, so tool loops send the model's reasoning back.
- `timeout_ms` on the `start_process` tool kills the process when the time is up. Before, it only changed the reported status. The timeout and `force_terminate` also kill the processes that the command started.
- The process tools keep the last 256 KiB of a process's output instead of all of it, and keep reading after output that is not UTF-8. Sending input to a process that doesn't read it fails after 10 seconds instead of blocking the process tools.
- Cancelling in an ACP editor stops the agent and its pending approvals. Before, it only closed the session, and the agent kept calling tools. The prompt now returns `cancelled` and the session stays usable.
- An agent can run again after a run failed or its future was dropped. The next run completes the history, which providers could otherwise reject.
- A tool call without arguments that is streamed from the Anthropic API has an empty object as its input instead of null.
- Tool parameter previews and `/history` no longer panic when they shorten text in the middle of a multi-byte character.
- `edit_block` and `read_multiple_files` no longer panic on multi-byte characters, `read_multiple_files` no longer hangs with a `concurrency` of 0, and `edit_block` no longer blocks other tasks while it looks for similar text.
- New Anthropic stop reasons, including `model_context_window_exceeded` and `schema_enforcement_failed`, no longer fail the whole response.
- The fetch tool's `start_index` and `max_length` count characters, as documented. They counted bytes, and a cut in the middle of a character was a panic. It also reads `robots.txt` from the port in the URL.
- SQLite queries that use `WITH` work when only some tables may be read. The names they define were treated as tables and refused.
- A failed `sqlite_bulk_insert` undoes the batch that failed. It used to leave a transaction open, which made later inserts fail. It also works inside an open transaction now.
- `PRAGMA table_info(users)` and similar pragmas work on SQLite tools with a configuration, which refused them unless the name was quoted.
- The AWS tool can call DynamoDB, SQS, SNS, STS, IAM, CloudFormation, CloudWatch and Step Functions. It sent every service the same request format, which these reject. For services with REST APIs, such as S3 and Lambda, and for EC2, it now returns an error that lists the supported services. Before, those calls failed or returned a web page.
- Invalid SQL such as `SELECT a MATCH` returns an error instead of a panic.
- Claude Opus 4.1 defaults to the US inference profile, the only one Bedrock offers for it.
- `mixtape-tools` builds again in new projects. Its open-ended `rusqlite` and `sqlparser` requirements accepted later releases with breaking API changes; they are now limited to `0.44` and `0.61`.

### Verification limits

- The models added in this release, including Gemma 4 on Bedrock's Mantle endpoint, were not tested with live requests. Their IDs, limits and request formats come from the providers' documentation.
- The AWS tool was tested against every service it supports with invalid credentials only. Each service recognized the request and rejected the credentials.

## [0.6.0] - 2026-11-04

### Added

- Claude Opus 5.5 Bedrock catalog entry, adaptive thinking and all five effort levels, with five-minute and one-hour prompt-cache checkpoints on Converse.
- Opus 5.5 request validation rejects disabled/manual thinking, forced tool calls, and sampling parameters before dispatch. Signed thinking blocks remain intact through streaming and persisted tool replay.
- Opt-in Opus 5.5 streaming and non-streaming reasoning/replay tests. Catalog membership and offline tests do not establish live account access or summary quality.

## [0.5.0] - 2026-09-23

### Added

- Runtime Bedrock model definitions and exact inference-profile targets, alongside an expanded typed model catalog.
- Explicit Bedrock Runtime Chat Completions and Responses providers, with signed requests, streaming, tool replay, and invocation metadata. Existing Converse callers do not switch APIs automatically.
- Reasoning replay, adaptive-thinking controls, JSON output schemas, tool-choice controls, and prompt-cache checkpoints for supported model/API combinations.
- Explicit 30-minute cache checkpoint requests for Kimi K3 Chat Completions and GPT-6 Astra Runtime Responses. Cache hits depend on the service; a requested TTL is not a measured retention guarantee.
- `mixtape-acp`: an Agent Client Protocol adapter for editor integration.
- SQLite tools with database- and table-specific read/write permissions.
- Opt-in synthetic Bedrock compatibility tests, including bounded Kimi transport retries without relaxing output or replay assertions.

### Changed

- **BREAKING**: `Model::name` and `BedrockModel::bedrock_id` now return strings borrowed from `self`, not necessarily static strings. Update callers that store these values beyond the model's lifetime.
- **BREAKING**: `ContentBlock`, `StreamEvent`, and `InvocationOutcome` have new variants. Update downstream exhaustive matches.
- **BREAKING**: text message blocks serialize as `{"type":"text","text":"..."}`. Check stored conversation compatibility before upgrading; retain provider-specific reasoning/replay state rather than converting it to plain text.
- All six workspace crates use version 0.5.0. Publishable internal dependencies are pinned to the same version, and the workspace lockfile is tracked for reproducible release checks.

### Fixed

- Preserve signed, redacted, and Responses reasoning through tool loops and persisted conversation replay.
- Accept completed zero-argument tool streams while still rejecting unfinished or malformed tool input.
- Preserve service/authentication/throttling error categories inside Bedrock streams and report cancellation separately from completion.
- Handle Kimi Responses reasoning events and Opus 4.8's verified disabled-thinking option.
- Release publishing now checks exact registry versions, stops on lookup or upload failures, includes `mixtape-acp`, and announces the GitHub Release only after every crate is published.

### Verification limits

- Astra Runtime explicit caching passed live streaming and non-streaming tool replay, with cache writes and subsequent hits observed.
- Kimi remains available, but this release-preparation run could not complete its live Chat cache/replay test: both cached attempts and the existing uncached baseline timed out without a response. Offline cache and retry regressions pass; this is not a clean live compatibility result.
- Catalog declarations do not establish account access, regional availability, data eligibility, or support for every API/control combination. No final application default model is selected by this release.

## [0.3.1] - 2026-02-20

### Added

- Claude Sonnet 4.6 model (200K context, 64K output)
- GLM 4.7 model (202K context, 131K output)
- GLM 4.7 Flash model (202K context, 131K output)
- MiniMax M2.1 model (204K context, 131K output)
- Qwen3 Coder Next model (256K context, 65K output)

## [0.3.0] - 2026-02-14

### Added

- **mixtape-server** *(experimental)*: HTTP server with AG-UI protocol support. API surface may change in future releases.
- Claude Opus 4.6 model (flagship, 200K context, 128K output)
- Claude Opus 4.1 model (200K context, 32K output)
- Nova 2 Sonic model (1M context, 65K output)
- Mistral Ministral 3B, 8B, 14B models
- Mistral Pixtral Large model
- Mistral Voxtral Mini 3B and Voxtral Small 24B models (speech+text input)
- Qwen3 32B, Qwen3 Coder 30B, Qwen3 Next 80B, Qwen3 VL 235B models
- Google Gemma 3 12B and 4B models
- DeepSeek V3.2 model
- Kimi K2.5 model
- Inference profile tests for models requiring `InferenceProfile::Global`
- `bedrock_provider_match!` macro in model_verification example to reduce boilerplate

### Changed

- **BREAKING**: Renamed `DeepSeekV3` to `DeepSeekV3_1` to match the model's actual version
- Split `pub use models::{...}` re-exports into per-vendor blocks to prevent `cargo fmt` from mixing vendor groupings
- Reordered Claude model definitions by family and version (Opus 4 → 4.1 → 4.5 → 4.6, then Sonnet, then Haiku)
- `mixtape-anthropic-sdk` now uses `version.workspace = true` instead of a hardcoded version

### Fixed

- Claude 3.7 Sonnet output token limit: 8,192 → 64,000
- Claude Haiku 4.5 output token limit: 8,192 → 64,000
- Claude Opus 4.5 output token limit: 32,000 → 64,000
- Stale `--providers` CLI flag in model_verification example docs (correct flag is `--vendors`)

## [0.2.1] - 2026-01-05

### Fixed

- Use i64 for rusqlite in session store for cross-platform compatibility
- Use i64 for rusqlite COUNT queries for cross-platform compatibility

## [0.2.0] - 2026-01-05

### Added

- Claude Sonnet 4.5 1M model support
- Tool grouping exports for filesystem and process modules
- `builder.add_trusted_tool()` convenience method
- Animated spinner for thinking indicator in CLI
- Improved tool execution event model for approval

### Changed

- Updated non-interactive examples to use `add_trusted_tool()`

## [0.1.1] - 2026-01-04

### Added

- Initial release of the mixtape agent framework
- **mixtape-core**: Core agent framework with conversation management, tool execution, and permission system
  - Support for AWS Bedrock provider (Claude models)
  - Support for Anthropic API provider
  - MCP (Model Context Protocol) client integration
  - Session persistence for conversation history
  - Flexible permission system for tool authorization
- **mixtape-anthropic-sdk**: Minimal Anthropic API client with streaming support
- **mixtape-tools**: Ready-to-use tool implementations
  - Filesystem tools (read, write, glob, grep)
  - Process management (bash execution)
  - Web fetching with robots.txt compliance
  - SQLite database operations
  - AWS SigV4 authenticated requests
- **mixtape-cli**: Session storage and REPL utilities for interactive agents

[Unreleased]: https://github.com/adlio/mixtape/compare/v0.7.0...HEAD
[0.7.0]: https://github.com/adlio/mixtape/compare/v0.6.0...v0.7.0
[0.6.0]: https://github.com/adlio/mixtape/compare/v0.5.0...v0.6.0
[0.5.0]: https://github.com/adlio/mixtape/compare/v0.4.0...v0.5.0
[0.3.1]: https://github.com/adlio/mixtape/compare/v0.3.0...v0.3.1
[0.3.0]: https://github.com/adlio/mixtape/compare/v0.2.1...v0.3.0
[0.2.1]: https://github.com/adlio/mixtape/compare/v0.2.0...v0.2.1
[0.2.0]: https://github.com/adlio/mixtape/compare/v0.1.1...v0.2.0
[0.1.1]: https://github.com/adlio/mixtape/releases/tag/v0.1.1
