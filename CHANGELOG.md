# Changelog

All notable changes to Aar Desktop will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).
Earlier versions: see the [GitHub releases](https://github.com/fischerf/aar-desktop/releases).

---

## [Unreleased]

---

## [0.1.17] - 2026-12-23

### Fixed
- **Aar sees images with your own model server** (llama.cpp, Qwen4 Engine, LM Studio and others that say so). Aar only
  guessed from the model's name, so screenshots reached you but not the model. Now it asks the server.

### Changed
- **Aar looks at its own drawings in Paint** and improves what does not look right, if the model understands images.
- **Bundled aar 0.5.8** ([release notes](https://github.com/fischerf/aar/releases/tag/v0.5.8)), which both changes need.

---

## [0.1.16] - 2026-12-22

### Changed
- **Bundled aar 0.5.7** ([release notes](https://github.com/fischerf/aar/releases/tag/v0.5.7)):
  - A model that understands images can look at picture files on your PC (PNG, JPEG, GIF, WebP) when it reads them;
    other models get a short note instead of unreadable characters.
  - Long output of a program keeps its end, where errors usually are; until now only the beginning reached the model.
  - Searching files with several endings at once (`*.{docx,pdf}`) finds them; until now such a search found nothing.
  - An `AGENTS.md` or `CLAUDE.md` in the working folder becomes part of Aar's instructions.
  - Conversation files are much smaller: the pieces of an answer as it was streamed are no longer saved twice.

## [0.1.15] - 2026-12-22

### Added
- **The model from *General* can describe the photos**, also on an OpenAI-compatible server (so far only Ollama). It
  must understand images and run on this PC or on a server of your own. The two small models remain available.
- **Describing photos stays out of the way**: it pauses while you chat with a model on the same PC (a photo in progress
  is dropped and done later) and, on Windows, while another program uses the graphics card heavily. The settings show
  what it is waiting for.
- Hints before you start: a separate photo model needs graphics memory of its own; without a graphics card the
  processor is busy for a while.

### Changed
- Photos are never sent to a provider on the internet; Ollama's cloud models are now refused for photos as well.

### Fixed
- The scrollbar in the settings, the setup and the conversation list no longer sticks out of the rounded corner, and
  the buttons below stay in place when you scroll to the end.

---

## [0.1.14] - 2026-12-21

### Added
- **Notice when an old aar of your own is running** instead of the included one (which is the only one updates of Aar
  Desktop renew): *Use the included one* switches over. A copy without an included aar points to the installer.

### Changed
- ⚙ → General → *Who answers?* only says “built in” when the included aar really runs; otherwise it names your own
  program and its version.

### Fixed
- Aar moves along when the displays change – new resolution or scaling, a monitor plugged in or out, the taskbar
  moved. It keeps its distance to the edges of its monitor and returns to its old place when the change is undone.

---

## [0.1.13] - 2026-12-18

### Changed
- **Thoroughness (reasoning effort) in plain words** — ⚙ → General → *This conversation* names the levels
  (*No thinking*, *Low*, *High*, …) in all three languages. The choice lists the levels the model really has and also
  appears for OpenAI-compatible servers whose profile sets `reasoning_effort` or `reasoning_levels`.
- **Bundled aar 0.5.6** ([release notes](https://github.com/fischerf/aar/releases/tag/v0.5.6)): the levels above,
  `/effort` typed in the chat, the full output of a command that ran into its time limit, answers cut off by the
  token limit of an OpenAI-compatible server are continued, and long tasks are no longer stopped as repetition
  when scripts only start alike.

### Fixed
- After switching the model in the settings, the other options of the conversation follow at once; the
  thoroughness choice used to keep the levels of the previous model. A change the agent refuses is reset.

---

## [0.1.12] - 2026-12-12

### Security
- **Bundled aar 0.5.5** ([release notes](https://github.com/fischerf/aar/releases/tag/v0.5.5)): follow-up for
  aar's `windows` sandbox, which Aar Desktop only uses with *Use the safety settings of the aar configuration*.
  Another name for the home folder (junction, link, `subst` drive, short name) is recognised and refused; existing
  folders inside `Windows`, `Program Files`, `ProgramData` and `AppData` are never given the *Low integrity* label;
  a sandbox folder an older aar had labelled is used as it is (and listed under ⚙ → General → Troubleshooting)
  instead of being refused.

---

## [0.1.11] - 2026-12-12

### Security
- **Safety profile for aar** — the widget starts aar with `AAR_SAFETY_PROFILE=desktop` (aar ≥ 0.5.4): whatever
  `~/.aar/config.json` (shared with the aar command line) says, Aar Desktop uses no sandbox that changes Windows
  folder permissions, always asks before writing files or running commands, and keeps aar's built-in block lists.
  If the config contains such settings, a card in the chat and a notice under ⚙ → Language model connection →
  Advanced say which ones are ignored. Experts can let the config's safety settings apply there
  (*Use the safety settings of the aar configuration*).
- **Repair lowered folder permissions** — older aar versions with the `windows` sandbox gave the working folder –
  for the widget the home folder – a Windows *Low integrity* label; programs started from there ran restricted and
  installers failed. At start the widget checks the home and working folder and offers *Repair*. Folders aar
  recorded as its sandbox workspaces are listed under ⚙ → General → Troubleshooting with *Reset*. Aar only touches
  folders it can have changed itself. Also `aar-desktop.exe --repair-integrity <json>`; `--diagnose` reports them.
- aar's question before its `windows` sandbox lowers the permissions of a folder counts as risky: it can only be
  allowed once or for one conversation, never “always”.

### Changed
- **Own working folder `Documents\Aar`** (when none is set) instead of the home folder: the agent's own files
  (conversations, `.agent`) stay out of the profile. Conversations of earlier versions are copied there once (the
  originals stay for the aar command line). aar's file tools keep access to Desktop, Documents, Downloads, Pictures
  and the photo folders (`AAR_EXTRA_ALLOWED_PATHS`, aar ≥ 0.5.4), no longer to the rest of the user folder
  (AppData, dotfiles).
- **Bundled aar 0.5.4** ([release notes](https://github.com/fischerf/aar/releases/tag/v0.5.4)): the `windows`
  sandbox never labels the home folder again and asks before it labels a folder; PowerShell commands that change
  permissions, ask for administrator rights or write to `HKLM` are blocked; safety profile `desktop` and
  `AAR_EXTRA_ALLOWED_PATHS` for the widget.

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
