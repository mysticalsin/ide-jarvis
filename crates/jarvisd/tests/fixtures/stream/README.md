# Stream wire fixtures

Hand-written fixtures in each provider's documented streaming wire format, used by
the unit tests in `crates/jarvisd/src/llm_stream.rs`. They were **not** captured from
live provider traffic (no provider keys are used in CI); they follow the public
streaming docs for OpenAI Chat Completions (`stream_options.include_usage`),
Anthropic Messages streaming events, Gemini `streamGenerateContent?alt=sse`
(CRLF framed), and Ollama `/api/chat` NDJSON.
