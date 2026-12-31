# local AI Agent

local AI Agent is a native Rust desktop app for local Qwen chat and code review on Fedora. It reads selected code and publishes draft findings to an open GitHub pull request when you click **Publish findings**. You can send the published review link to your coding agent or request fixes through a configured GitHub integration.

## Run from source

Install a current Rust toolchain with Cargo, GTK 4 development libraries, and Git. Install the GitHub CLI for pull request reviews.

```bash
sudo dnf install gcc pkgconf-pkg-config gtk4-devel git gh
cargo run --locked
```

local AI Agent defaults to your local llama.cpp server at `http://127.0.0.1:11434/v1`, model `qwen4-35b-a3b`, with a 32,768 token context. **Settings → Local Qwen** lets you change the URL, model and token limits. **Test connection** checks the server's chat token endpoint. Use a loopback IP address and a llama.cpp build that supports `/v1/chat/completions/input_tokens`.

To install the app and its desktop launcher for your Linux user, run the following from the repository root. The installer uses Python 3 to locate Cargo's output and write the launcher. To install a supplied executable, pass its path as the script’s only argument.

```bash
bash packaging/install-local.sh
```

## Chat and review

- **Chat** streams Qwen’s responses and saves conversations on this PC. Attach a UTF-8 text file with **Attach text**. Use **Check tokens** to see the current message and history budget. Press Ctrl+Enter to send and use **Stop** to cancel a reply.
- **Review** can load an open GitHub PR by URL or read the staged and unstaged tracked changes against HEAD in a local repository. Choose which patches to include. Attach local text files for a local review or enter repository-relative paths to add files from the PR’s head commit. Use a saved review prompt from Settings.
- **Findings** shows severity, file, line, evidence and impact. Edit or remove findings and click **Publish findings** to post one PR conversation comment. The comment records the reviewed commits and lists changes outside the review. Click **Copy link** to hand it off manually. Saved reviews can be reopened from the scope panel. **Discuss in chat** starts a local conversation from a review’s findings.
- **Request fixes** uses the default coding agent configured in **Settings → Coding agents**. It dispatches a request through GitHub using the selected provider profile. See [GitHub setup](docs/github.md).

local AI Agent stores new history and settings in `${XDG_DATA_HOME:-~/.local/share}/lumina-desktop`. The Python app’s data is available separately in `~/.local/share/local-coder`. The Rust version starts with an empty history. Existing inference and web services can be managed independently.

## Maintain local AI Agent in VS Code

Open the repository folder in VS Code and install the recommended rust-analyzer extension. Start the app with `cargo run --locked` from the integrated terminal.

| Path | Responsibility |
| --- | --- |
| `src/main.rs` | GTK application entry point |
| `src/ui/` | GTK screens, Markdown rendering, and application state |
| `src/model.rs` | llama.cpp token counting and streaming |
| `src/review.rs` | Diff selection, structured findings and report formatting |
| `src/github.rs` | Git, GitHub CLI, comment publishing and fix requests |
| `src/store.rs` | Local history and settings |

Before opening a PR, run the following from the repository root.

```bash
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```
