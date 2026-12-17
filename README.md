<p align="center">
  <img src="assets/brand/icon.png" alt="Axon icon" width="128" height="128" />
</p>

<h1 align="center">Axon</h1>

<p align="center">
  <a href="https://github.com/cresmarmat-an/axon/actions/workflows/ci.yml"><img src="https://github.com/cresmarmat-an/axon/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI status" /></a>
  <a href="https://github.com/cresmarmat-an/axon/actions/workflows/release.yml"><img src="https://github.com/cresmarmat-an/axon/actions/workflows/release.yml/badge.svg" alt="Release status" /></a>
</p>

<p align="center">A desktop AI companion that sees your screen and uses your mouse and keyboard to get things done.</p>

Axon lives at the edge of your screen as Ion, a little violet vinyl toy with a glowing antenna. Click Ion, or press
`Ctrl+Alt+Space`, and a prompt bar opens beside it. Type or say what you want, and the model
you picked looks at the screen, then clicks, types and scrolls until the task is done. After
every action it looks again, so it can tell whether the click landed and correct course, and
the bubbles under the bar show what it is doing and what it sees. Axon's own windows are
hidden from every screenshot it takes, so the model only sees your apps. Right-click Ion to
open Settings. Windows comes first; Linux, macOS, Android and iOS follow
once the Windows version is stable.

## Installing

Download `axon-windows-x64.zip` from the [latest release](https://github.com/cresmarmat-an/axon/releases/latest),
extract it, keep `axon.exe` and `axon-bridge.exe` in the same folder and run `axon.exe`. The
programs are not code-signed yet, so the first launch may show a Windows SmartScreen warning;
choose More info, then Run anyway.

The `.msix` file on each release is the Microsoft Store upload. It stays unsigned until the
Store signs it, so Windows refuses to install it from a double-click with a certificate error
such as `0x800B010A`. Use the zip until Axon is in the Store.

## Models

Axon talks to the AI tools you already use, and the model list in the prompt bar shows only
the models each tool reports when Axon asks it. Nothing is built in, so a new model shows up
as soon as your CLI or API offers it.

| Provider | What you need |
| --- | --- |
| Claude | The [Claude Code](https://code.claude.com/docs) CLI (`claude`), signed in |
| OpenAI | The [Codex](https://github.com/openai/codex) CLI (`codex`), signed in |
| Gemini | The Antigravity CLI (`agy`), signed in. Axon adds its own tools to the CLI's MCP config the first time, after backing the file up |
| Your own API key | An Anthropic key, or a key for any OpenAI-compatible API. Keys are kept in Windows Credential Manager |

On first launch Axon finds the CLIs you have installed and picks the first model one of them
reports. A CLI that is missing gets an **Install** button that opens its download page, and
one that is not signed in gets a **Sign in** button that opens it in a console. If a CLI is
not on your `PATH`, set its location in Settings, Models.

## Control

By default Axon asks before every click, keystroke or drag; looking at the screen never needs
a yes. Settings, Control has **Act without asking** for when you want it to work alone. While
it drives, a banner says so, and moving your mouse or pressing `Ctrl+Alt+Escape` stops it at
once. Settings, Control also decides whether Axon looks at the screen after every action and
how long it waits for the screen to settle first.

## Voice

Hold `Ctrl+Alt+V`, or tap the mic in the prompt bar, and talk. Axon uses the speech
recognition built into Windows, so there is no key or download. When you stop talking the
words land in the prompt and are sent; turn that off in Settings, General to review them
first. If Windows' online speech recognition is off, or the microphone is blocked, Axon says
which one and opens the right Windows settings page with one click.

All three shortcuts can be changed in Settings, General.

## Building from source

You need Rust 1.95 or later. On Windows that also means the MSVC build tools and the Windows
SDK.

```sh
cargo run -p axon                       # run the app
cargo test --workspace                  # tests
cargo clippy --workspace --all-targets  # lints
cargo build --release -p axon -p axon-agent
```

The release build puts `axon.exe` and `axon-bridge.exe` in `target/release`. The CLIs start
`axon-bridge` to reach the screen and input tools, so keep the two files together.

On Linux, install the libraries listed in [.github/workflows/ci.yml](.github/workflows/ci.yml)
first.

### Adding to Axon

Icons, settings pages, providers, API formats and tools are each one file in a catalog folder.
A build script picks up every file in the folder, so adding one never means editing a list
somewhere else:

| Folder | Each file adds |
| --- | --- |
| `app/src/icons` | An animated icon |
| `app/src/pages` | A page in Settings |
| `crates/axon-agent/src/providers` | A provider in the model list |
| `crates/axon-agent/src/api_formats` | An API format for your own keys |
| `crates/axon-agent/src/tools` | A tool the model can use |

Colors, sizes and timings live in [assets/theme.toml](assets/theme.toml). A `theme.toml` in
Axon's config folder overrides any of them without a rebuild.

## Releases

The CI workflow checks every push and pull request to `main` on Linux and Windows, and builds
an MSIX package on Windows. To publish a release, set the new version in `Cargo.toml`, rename
the Unreleased section of [CHANGELOG.md](CHANGELOG.md) to the new version, commit, and push a
matching tag. Replace `YOUR_TAG` with the new version number after a `v`:

```sh
git tag YOUR_TAG
git push origin YOUR_TAG
```

The release workflow then builds a zip of the two executables for running Axon directly and
the MSIX package for the Store, and attaches them to a GitHub Release with a `SHA256SUMS` file.
The release notes are that version's changelog section followed by
[packaging/release-install.md](packaging/release-install.md), which tells people which file
to download.

### Microsoft Store

The MSIX goes to the Store unsigned, and the Store signs it when it is published. Before the
first upload, reserve the name in Partner Center and copy the three values from the product's
Product identity page into repository variables under Settings, Secrets and variables,
Actions, Variables:

| Variable | Value |
| --- | --- |
| `AXON_MSIX_IDENTITY_NAME` | Package/Identity/Name |
| `AXON_MSIX_PUBLISHER` | Package/Identity/Publisher |
| `AXON_MSIX_PUBLISHER_DISPLAY_NAME` | Package/Properties/PublisherDisplayName |

Without them the package uses a local test identity, which is fine for trying it out but will
not be accepted by the Store. To install a local build, sign it with a test certificate first.
[packaging/msix/pack.ps1](packaging/msix/pack.ps1) builds the package and explains how.

## License

Apache-2.0. See `LICENSE`.
