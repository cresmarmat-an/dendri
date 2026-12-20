# Changelog

## Unreleased

## 0.1.0

- Faster: Dendri makes out your words in about two thirds of the time it took, by keeping the recognizer's working memory in place between words instead of copying it every word, and by using all but one of the processor's threads. Claude's replies now stream in word by word, so Dendri shows and starts saying the first sentence while the rest is still being written. The log times every stage, from the last words arriving to the first reply, the first action and each spoken line.
- Smoother: Dendri glides from one pose into the next whenever its mood changes, and the new mood's rings, sound arcs and dots fade in, instead of everything jumping at once.
- Dendri's antenna glows with your voice: the bead goes dim when you are quiet, brightens and swells as you talk louder, and light climbs the stalk from its head to the bead.
- Dendri understands speech itself, offline: Whisper base listens for English and Filipino, so accents no longer leave Windows' recognizer with no words. Dendri records the microphone, hands over each phrase when you pause, and drops coughs, clicks and steady background noise. Windows speech stays as a choice in Settings, General and as the fallback. The log names the recognizer and the language it heard.
- Dendri has its own voice: young, natural and offline, with no account, key or download. It is the Kokoro speech model with a blend of its voices, spoken as it is with no pitch change, and it ships in a `voice` folder beside the app. The next sentence is made while the current one plays, and Dendri's mouth now moves only while sound is actually playing. The voices that come with Windows stay in Settings, Voice, and Dendri falls back to one if its own voice is missing.
- Dendri looks like it hears you: while you talk it comes out of the screen edge, leans toward the screen with a hand cupped to its head, perks its antenna, opens its eyes wide and takes in sound arcs, and its bead swells and glows with your voice. Once you stop it shows its thinking look while it makes out your words, and `Esc` twice or the stop shortcut drops them. Thinking dots rise while it works on a phrase and keeps listening.
- Voice input shows that it hears you: the rings around the mic move with your microphone's level while Dendri listens. A session that heard nothing no longer ends silently. Dendri says whether the microphone stayed silent (and names it), was blocked, or picked up sound with no words in it, with the Windows settings page that fixes it, and the log names the microphone and why each session ended.
- Dendri's desktop tools now work with the OpenAI (Codex) CLI out of the box. Codex was declining them under its approval settings; Dendri now clears its own tools for Codex and nothing else, and still asks before terminal commands.
- Dendri talks back: replies are read aloud as they stream in, and its mouth, arm and antenna move while it speaks. Talking to it, `Esc` twice, the stop shortcut or a new request cuts it off. Settings, Voice picks when it speaks, the voice, speed and volume.
- Follow-ups carry your last few requests and Dendri's answers, so "now save it" knows what "it" is. A quiet spell of 15 minutes starts a new conversation; Settings, General can change or turn this off.
- A new persona: calm, concise and polite, with a dry wit when the moment allows. Dendri leads with the result, confirms exactly what it changed and points out what you are likely to need next.
- The pointer is now a small Dendri drawn from the mascot's own art. Dendri sends it out when a task starts, it walks from spot to spot and back home at the end, and it does every action with its hand: each click happens as it pushes down, and each drag starts once it has a grip.
- Settings pages fade smoothly under the header and footer instead of being cut off, and the Settings window fits screens scaled to 150% and more.
- Dendri has its own pointer drawn over your apps that bobs, leans, presses and holds on. Your mouse stays yours: clicks, scrolls and text go through Windows UI Automation or straight to the app's window. Games, engine canvases and drags borrow your pointer for a moment, say so and put it back where it was.
- Dendri acts without asking by default and asks before every terminal command, with a switch for each in Settings, Control and a time limit for commands.
- A Settings switch to include Dendri in screenshots, off by default.
- **Act without asking** now turns on and off with one click.
- Startup logs how long each stage takes.
- wgpu runs on Direct3D 12 alone on Windows, which fixes a crash at every start on Intel graphics whose Vulkan driver fails. If a graphics driver ever crashes before Dendri draws, the next start switches to OpenGL by itself. The log names the GPU, driver and graphics API.
- No more glass box or shadow around Dendri: the window's own surface is cleared to see-through, the one-pixel shadow strip along its top is gone, and wgpu is the default renderer because it presents with per-pixel alpha. A Windows CI check captures Dendri over a magenta screen and fails on any edge pixel that is not the backdrop. OpenGL stays as the fallback.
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
