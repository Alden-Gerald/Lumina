# Relay

Relay is the successor to Lumina. It's a desktop workbench for AI chat and coding with local and cloud models, built with Tauri, Rust, and React.

**Chat** is for conversations and questions. It uses the conversation and any files you attach, up to three UTF-8 text files per message and 48 KB per file.

**Work** groups coding chats by Git project and runs tasks in isolated worktrees. Choose a workflow in the composer.

- **Single model** is suited to focused changes like bug fixes. Pick one model and a reasoning effort it supports. Relay uses that model to propose edits and runs your repository checks.
- **Orchestrated** splits the task into Plan, Work, and Review, with a configurable model for each role.

**Follow-ups in the same chat** build on previous work. After a run ends, you can change the models or workflow and send another instruction. Relay uses recent conversation context and continues locally from the existing worktree's current commit.

The Work sidebar shows run status and model settings and provides access to Side Chat and a worktree terminal.

## Run on this Fedora machine

Run `./Launch-Relay` from this folder. Relay can find Ajax next to this folder or in the installed Relay directory. Set `RELAY_AJAX_DIR` to use another location. The launcher starts local servers as needed and stops the ones it started when the app closes. The model server can take a few seconds to load. Its log is in `state/ajax.log`.

1. Leave **Auto-select project** selected to match the task to a Git repository. Relay searches your configured project directories or, when the list is empty, **Applications**, **Projects**, **projects**, and **src** under your home folder. Use **Browse for project folder…** to select a folder yourself or **Settings → Project directories** to set where Relay searches.
2. Under **Repository access**, choose a repository and enter its test command. Tests run in a disposable copy of the checked-out files with no network. The copy uses tools already available in `/usr`. If the build needs additional inputs, prepare a dedicated directory with those inputs and set **Offline test dependencies** to its absolute path. The test command can read it at `/test-dependencies`. After fixing the settings, use the retry button in the task transcript.
3. For GitHub publishing, use **Sign in with GitHub** or an existing GitHub CLI session. Enable publishing for each repository you want Relay to use and set the allowed actions for each role.
4. Choose a workflow, select your models and **Access** mode, and submit a task. When project discovery is uncertain, choose or browse for a repository in chat.

Work chats appear under **No folder** until Relay knows their repository. Relay files them under the project automatically and shows the destination in a banner when work begins. Use **Move chat to…** to change the sidebar folder during or after the run.

**Ask for approval** is the default. Relay pauses before applying each valid proposed set of edits and before starting GitHub publishing. **Approve for me** uses the Review model in Orchestrated mode or the selected model in Single model mode. **Full access** runs permitted repository actions automatically. The task summary shows the access selected for that run. Repository permissions, worktree isolation, and the test sandbox apply in all three modes.

Relay opens a draft pull request for a new publishing run. In Orchestrated mode, passing checks and AI review can mark it ready for human review. In Single model mode, Relay opens the draft after repository checks pass. Failed build and test retries are counted separately from failed review retries. The app does not merge pull requests.

## Providers

Open **Settings → Providers** to check the account used by your installed Codex, Claude Code, or Antigravity CLI. Relay uses T3 Code to discover signed-in models and send text requests. Sign-in opens the provider’s own flow. Relay reads Codex limits through its app-server. Antigravity runs `agy usage` in a sidebar tab, and Claude limits are available through `/usage` in Claude Code. Connecting an account here leaves the provider and billing choices in your orchestration presets unchanged. Use **Refresh** to look for account or catalog changes.

The Linux installer `./t3/install-backend` builds the versioned T3 Code backend into `~/.local/opt/relay/t3-code`. Set `RELAY_T3_BACKEND` to select a different installation. Relay starts a private loopback backend for each request. It supplies the selected CLI login, an empty workspace, and text input. Relay runs Work approvals, edits, tests, and publishing through its existing workflow.

- **Local** uses llama.cpp at `127.0.0.1:18767` by default. Change the port with `RELAY_LOCAL_PORT`. The launcher starts the publisher’s Ajax 9B Q4 model and LoRA adapter with automatic Vulkan offloading. Models and executables were downloaded from the [Ajax model repository](https://huggingface.co/pewdsiepie/Ajax-9B-GGUF) and the [llama.cpp b13876 release](https://github.com/ggml-org/llama.cpp/releases/tag/b13876). Run `sha256sum -c models.sha256` inside the Ajax folder to check the weights.
- **Project discovery** combines repository names and descriptions with an optional local MiniLM embedding server at `127.0.0.1:18768`. Set `RELAY_EMBEDDING_PORT` to change the port. The supplied weights are from [All-MiniLM-L6-v2-Embedding-GGUF](https://huggingface.co/second-state/All-MiniLM-L6-v2-Embedding-GGUF).
- **Direct APIs** read `ANTHROPIC_API_KEY`, `OPENAI_API_KEY` or `GEMINI_API_KEY` from the launcher environment. Use a model ID available to your account. Provider credentials are never saved in the chat history.
- **Antigravity** uses the model catalog exposed by the signed-in Google account. The picker shows the available models and each model’s advertised reasoning levels.
- **Claude Code** can run as a text provider on Linux with its tools disabled, a temporary home and an Anthropic API key. Rust handles all project edits, tests and publishing. Codex CLI and Gemini CLI currently use the configured fallback only. Relay stops the task if no compatible connection is available.
- **GitHub** authorizes through `gh`. Relay enforces repository, role and action rules itself. GitHub-side restriction can also be applied with a repository-scoped credential supplied through `GH_TOKEN`. No custom GitHub App has been registered.

## Build and verify

Install Node, pnpm, Rust and the [Tauri platform prerequisites](https://v2.tauri.app/start/prerequisites/). To build and launch on Linux, run these commands from the repository root.

```sh
pnpm install --frozen-lockfile
pnpm desktop
install -Dm755 src-tauri/target/release/relay linux/relay
./Launch-Relay
```

The test sandbox uses Linux and bubblewrap. Other platforms need their own packaging and test isolation.

Run `pnpm build` to typecheck the frontend and build its assets. Run `cargo test --manifest-path src-tauri/Cargo.toml` to verify edit restrictions and the isolated test runner. After starting Ajax, run `cargo test --manifest-path src-tauri/Cargo.toml complete_task_with_ajax -- --ignored --nocapture` to exercise the complete local workflow in a disposable Git repository.

The Linux executable, Ajax inference and the local Plan, Work and Review flow were verified on this machine. Live GitHub publishing and cloud credentials were not exercised.
