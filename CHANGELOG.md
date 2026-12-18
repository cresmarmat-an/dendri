# Changelog

## Unreleased

- Dendri has its own pointer, a violet hand drawn over your apps that bobs, leans, presses, grabs and pulses. Your mouse stays yours: clicks, scrolls and text go through Windows UI Automation or straight to the app's window. Games, engine canvases and drags borrow your pointer for a moment, say so and put it back where it was.
- Dendri acts without asking by default and asks before every terminal command, with a switch for each in Settings, Control and a time limit for commands.
- A Settings switch to include Dendri in screenshots, off by default.
- **Act without asking** now turns on and off with one click.
- Startup logs how long each stage takes.
- wgpu runs on Direct3D 12 alone on Windows, which fixes a crash at every start on Intel graphics whose Vulkan driver fails. If a graphics driver ever crashes before Dendri draws, the next start switches to OpenGL by itself. The log names the GPU, driver and graphics API.
- No more glass box or shadow around Dendri: the window's own surface is cleared to see-through, the one-pixel shadow strip along its top is gone, and wgpu is the default renderer because it presents with per-pixel alpha. A Windows CI check captures Dendri over a magenta screen and fails on any edge pixel that is not the backdrop. OpenGL stays as the fallback.

## 0.1.0

- Dendri, a violet vinyl toy, peeks out from the screen edge with a tilt, waves on hover, dozes when idle and opens the prompt bar on click or with `Ctrl+Alt+Space`.
- The prompt bar is one clean row beside Dendri: the prompt, send, voice and settings, with Dendri's progress as bubbles underneath and no window behind any of it. You pick the model in Settings, where the list shows only the models each CLI or API reports.
- Memory: Dendri keeps one-line notes about how you work, on your computer only, and sends the ones that fit each request. Settings, Memory shows every note to edit or delete, forgets everything on request and can be switched off. Anything that looks like a password, key, code or account number is never kept.
- Dendri's windows are plain borderless popups from the first frame and stay that way, so no title bar, frame or window buttons ever flash over Dendri or the bar. A Windows test restyles a window 200 times the way the windowing library does and fails if a frame comes back or gets painted.
- Only one Dendri runs at a time, and a shortcut another app already owns comes with a free one to switch to in one click.
- A run that ends without a reply now says why, with what the CLI printed, instead of doing nothing.
- Providers for the Claude Code, Codex and Antigravity CLIs, and for your own Anthropic or OpenAI-compatible API keys, kept in Windows Credential Manager.
- Screen, mouse and keyboard tools for the model. Dendri looks at the screen after every action, tells the model what each step was for, shows what it sees in the bar, and hides its own windows from every screenshot.
- Dendri shows where it points on top of your other apps: its pointer with the current step, click ripples, drag trails, scroll arrows and labeled boxes around what it points out. Clicks pass through, it never takes focus, screenshots leave it out, and Settings, Control can turn it off.
- Ask-first control by default, with an Act without asking mode, a driving banner, mouse take-over, and a stop from any app by pressing `Esc` twice or `Ctrl+Alt+Escape`. Apps still get their `Esc`, and Dendri's own key presses never count.
- Voice: hold `Ctrl+Alt+V` or tap the mic to talk, using the speech recognition built into Windows. Dendri starts on the request at your first pause, hears the rest as you go, and only acts once you stop talking. Talking during a task adds to it.
- Talk without a shortcut, off by default: say "Hey Dendri", or your own wake phrase, then what you need, and a short pause ends it. A mic badge on Dendri shows whenever the microphone is open, even with Dendri tucked into the edge.
- Works out of the box: Antigravity connects to Dendri's tools on its own after backing up its MCP config, missing or signed-out CLIs get Install and Sign in buttons, and the first reported model is picked on first launch.
- Spring-based animations, soft shadows that never cut off, premium animated icons, and accents in Dendri's own violet and cyan.
- Settings window for shortcuts, models, API keys, memory, control, voice, appearance and the theme.
- MSIX packaging for the Microsoft Store and CI on Linux and Windows.
