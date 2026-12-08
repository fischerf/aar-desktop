# Changelog

All notable changes to Aar Desktop will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).
Earlier versions: see the [GitHub releases](https://github.com/fischerf/aar-desktop/releases).

---

## [Unreleased]

---

## [0.1.10] - 2026-12-08

### Fixed
- **Own OpenAI-compatible server with `read_timeout`** — with a profile of type `openai` that sets
  `extra.read_timeout` (e.g. `null` for slow local models), every prompt failed with
  `TypeError: Invalid timeout` in `aar.log`: the bundled openai 3.x runs on `httpx2` and rejected the timeout aar
  passed. Fixed in the bundled aar 0.5.3.

### Changed
- **Bundled aar 0.5.3** ([release notes](https://github.com/fischerf/aar/releases/tag/v0.5.3)): the `read_timeout`
  fix above; `httpx2` request lines stay out of the log; upper bounds for the provider SDKs (`openai<4`,
  `anthropic<3`, `google-genai<4`), so a new major version only reaches the bundled runtime after it has been
  tested.

---

## [0.1.9] - 2026-12-07

### Added
- **Context size of an own server in the settings** — ⚙ → Language model connection → Context size shows the size
  the server reported at the agent's start as the field's placeholder ("automatic – from the server: 65536"). When
  the server reports none (or does not answer in time), the settings warn that long tasks will not be condensed and
  stop at the server's limit, and point to the field; `aar.log` gets a line either way, right after
  "Agent starten".

### Fixed
- **aar knows the context size of an own OpenAI-compatible server** — with no size set, the widget asks the server
  (`/models`: `max_model_len`, `context_length`, …; llama.cpp `/props`, LM Studio `/api/v0/models`) and starts aar
  with `--context-window`. Without it aar never compacts, and long tasks ended with the server's
  "prompt too long" error.
- **`generic` with an address ending in `/v1`** — the widget hands aar the chat endpoint (`…/v1/chat/completions`);
  *Test* sends a 1-token chat request instead of only reading the model list.

### Changed
- **No API key for an own server with OpenAI** — with the provider OpenAI and an own server address (llama.cpp,
  vLLM, …), saving, the start check, the setup assistant and *Test* no longer ask for a key (aar sends a
  placeholder). OpenAI's own service and the other providers still need one.
- **Bundled aar 0.5.2** ([release notes](https://github.com/fischerf/aar/releases/tag/v0.5.2)): compaction starts when the real context is full, and a
  "prompt too long" from the server compacts and repeats the step; `openai`/`generic` read the model's reasoning
  without profile settings and send it back with the history (keeps the server's KV cache valid); `aar acp` without
  a config file turns on streaming and, with a known context size, summarize compaction and
  `max_tokens` = a quarter of the window (at most 32768); the `openai` provider needs no API key for own servers.
