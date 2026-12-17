# Changelog

## 0.2.0

- The glass box behind Ion and the prompt bar is gone. The bar is one row beside Ion: the prompt, the model, send and voice, with Axon's progress as bubbles underneath.
- Ion tilts and peeks out from the screen edge, and stays whole at every size.
- Spring-based animations, deeper shadows that no longer cut off when a list scrolls, and redrawn icons with soft fills, a glow on hover and a press that sinks.
- The send button matches the settings button.
- Voice: hold `Ctrl+Alt+V` or tap the mic to talk, using the speech recognition built into Windows.
- Axon looks at the screen after every action, tells the model what each step was for, and shows what it sees in the bar.
- Antigravity connects to Axon's tools on its own, backing up its MCP config first.
- Install and Sign in buttons for missing or signed-out CLIs, and the first reported model is picked on first launch.

## 0.1.0

- Ion, Axon's vinyl toy mascot, docks at the screen edge, waves on hover, dozes as it tucks away when idle and opens the prompt bar on click or with `Ctrl+Alt+Space`.
- Prompt bar with a model picker that lists only the models each CLI or API reports.
- Providers for the Claude Code, Codex and Antigravity CLIs, and for your own Anthropic or OpenAI-compatible API keys, kept in Windows Credential Manager.
- Screen, mouse and keyboard tools for the model. Axon's windows are hidden from its own screenshots.
- Ask-first control by default, with an Act without asking mode, a driving banner, mouse take-over and a `Ctrl+Alt+Escape` stop.
- Settings window for shortcuts, models, API keys, control, appearance and the theme.
- MSIX packaging for the Microsoft Store and CI on Linux and Windows.
