# Changelog

## 0.1.0

- Ion, Dendri's violet vinyl toy mascot, peeks out from the screen edge with a tilt, waves on hover, dozes when idle and opens the prompt bar on click or with `Ctrl+Alt+Space`.
- The prompt bar is one clean row beside Ion: the prompt, the model, send and voice, with Dendri's progress as bubbles underneath. The model list shows only the models each CLI or API reports.
- Providers for the Claude Code, Codex and Antigravity CLIs, and for your own Anthropic or OpenAI-compatible API keys, kept in Windows Credential Manager.
- Screen, mouse and keyboard tools for the model. Dendri looks at the screen after every action, tells the model what each step was for, shows what it sees in the bar, and hides its own windows from every screenshot.
- Ask-first control by default, with an Act without asking mode, a driving banner, mouse take-over and a `Ctrl+Alt+Escape` stop.
- Voice: hold `Ctrl+Alt+V` or tap the mic to talk, using the speech recognition built into Windows.
- Works out of the box: Antigravity connects to Dendri's tools on its own after backing up its MCP config, missing or signed-out CLIs get Install and Sign in buttons, and the first reported model is picked on first launch.
- Spring-based animations, soft shadows that never cut off, and premium animated icons.
- Settings window for shortcuts, models, API keys, control, voice, appearance and the theme.
- MSIX packaging for the Microsoft Store and CI on Linux and Windows.
