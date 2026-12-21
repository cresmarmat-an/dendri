<p align="center">
  <img src="assets/brand/icon.png" alt="Dendri icon" width="128" height="128" />
</p>

<h1 align="center">Dendri</h1>

<p align="center">
  <a href="https://github.com/cresmarmat-an/dendri/actions/workflows/ci.yml"><img src="https://github.com/cresmarmat-an/dendri/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI status" /></a>
  <a href="https://github.com/cresmarmat-an/dendri/actions/workflows/release.yml"><img src="https://github.com/cresmarmat-an/dendri/actions/workflows/release.yml/badge.svg" alt="Release status" /></a>
</p>

<p align="center">A desktop AI companion that sees your screen and uses your mouse and keyboard to get things done.</p>

Dendri lives at the edge of your screen as a little violet vinyl toy with a glowing antenna. Click Dendri, or press
`Ctrl+Alt+Space`, and a prompt bar opens beside it. Type, paste or say what you want, as long as
you like: the box grows with your text, Enter sends and Shift+Enter starts a new line, and the
only limit is your model's own. Copy, cut and paste work in every box in Dendri. While Dendri
works, type more and the Stop button turns into Send: your words go to the task under way with
its next step, and if it finishes first they become the next request. The model
you picked looks at the screen, then clicks, types and scrolls until the task is done. After
every action it looks again, so it can tell whether the click landed and correct course, and
the bubbles beside the bar stay short: one line for what it is doing now, its answer, the
question before an action and anything that went wrong (Settings, Control can add a picture of
what it sees). Every step is in the log. Dendri's own windows are
hidden from every screenshot it takes unless you switch that on, so the model only sees your
apps, and Dendri clicks with its own pointer while your mouse stays yours. Right-click Dendri to
open Settings, where the search box above the pages finds any setting by its words and Quit Dendri
sits under About. Windows comes first; Linux, macOS, Android and iOS follow
once the Windows version is stable.

## Installing

Download `dendri-windows-x64.zip` from the [latest release](https://github.com/cresmarmat-an/dendri/releases/latest),
extract it, keep `dendri.exe`, `dendri-bridge.exe` and the `voice` folder together and run `dendri.exe`. The
programs are not code-signed yet, so the first launch may show a Windows SmartScreen warning;
choose More info, then Run anyway.

The `.msix` file on each release is the Microsoft Store upload. It stays unsigned until the
Store signs it, so Windows refuses to install it from a double-click with a certificate error
such as `0x800B010A`. Use the zip until Dendri is in the Store.

### If Dendri does not start

Dendri keeps a log of every start at `%LOCALAPPDATA%\Cresmar\Dendri\data\logs\dendri.log`, and a
failed start or a crash shows a message that points to it. Dendri draws with wgpu on Direct3D 12
by default. When that cannot start, Dendri starts again with OpenGL and keeps that choice, and when
the graphics driver crashes before Dendri draws anything, the next start uses OpenGL on its own.
To switch back, pick wgpu under Settings > Appearance > Renderer, or set `DENDRI_RENDERER` to
`glow` or `wgpu` before starting it.

## Models

Dendri talks to the AI tools you already use. You pick the model in Settings, Models, and the
list there shows only the models each tool reports when Dendri asks it. Nothing is built in, so a new model shows up
as soon as your CLI or API offers it.

| Provider | What you need |
| --- | --- |
| Claude | The [Claude Code](https://code.claude.com/docs) CLI (`claude`), signed in |
| OpenAI | The [Codex](https://github.com/openai/codex) CLI (`codex`), signed in |
| Gemini | The Antigravity CLI (`agy`), signed in. Dendri adds its own tools to the CLI's MCP config the first time, after backing the file up. A background run cannot ask you about the CLI's own file and terminal tools, so Dendri has the model use Dendri's tools instead, and names the tool if the CLI still stops for one |
| Your own API key | An Anthropic key, or a key for any OpenAI-compatible API. Keys are kept in Windows Credential Manager |

On first launch Dendri finds the CLIs you have installed and picks the first model one of them
reports. A CLI that is missing gets an **Install** button that opens its download page, and
one that is not signed in gets a **Sign in** button that opens it in a console. If a CLI is
not on your `PATH`, set its location in Settings, Models.

## Control

Dendri controls your computer without asking by default, terminal commands included. Turn off
**Act without asking** in Settings, Control and every click, keystroke and command waits for your
yes, with its full text in front of you. Settings, Control also has a time limit after which a
command and everything it started are stopped. While Dendri drives, a banner says so,
and pressing `Esc` twice or `Ctrl+Alt+Escape` stops it at once. `Esc` twice works from any app
while Dendri is busy; each app still gets its `Esc`, and Dendri's own key presses never count.
Turn it off in Settings, General. Settings, Control also decides whether Dendri looks at the
screen after every action and how long it waits for the screen to settle first.

Dendri clicks what it means to click. Every screenshot the model gets comes with a numbered list
of the controls in the window you are using, read from Windows UI Automation (the accessibility
interface screen readers use): each button, field, link, tab, menu item and list item with its
name and exact place. The model acts on a control by its number, and Dendri presses, fills or
opens that control itself, so the click cannot land a few pixels off or on something lying on
top of it. Only what an app does not describe, such as a game or a drawing canvas, is clicked
by its spot in the screenshot. The log times each look: the capture, its encoding and the
reading of the controls.

Your mouse stays yours. When a task starts, Dendri sends out a small Dendri that walks across
the screen to each spot and does the action with its hand: the click happens as it pushes
down, and a drag starts once it has a grip and ends when it lets go. It walks home when the
task ends, and shows its listening rings while it waits for your yes. Walks take under a
second, and an action never waits more than 2.5 seconds for it. It works controls through Windows UI Automation (press, toggle, select, expand,
scroll and set text) and sends the click or wheel to the window itself where a control has no
such pattern, so you can keep working while it does. Browsers and apps built on them (Chrome,
Edge, Electron apps), File Explorer, the Start menu and Store apps ignore a click sent to their
window, so there Dendri uses UI Automation and, where a control has no pattern, borrows your
pointer at once instead of first sending a click that does nothing. Games and engine canvases such as Unity,
Unreal, SDL, GLFW and Source only take real mouse input, and every drag needs it too. For those,
Dendri borrows your pointer for a moment, says so in its bubble and puts it back exactly where
it was; moving the mouse during that moment takes it back and stops the task. The lists of
apps that only take real input, or only take UI Automation, are in Dendri's settings file, and
**Borrow your pointer when needed** in Settings, Control turns borrowing off.

On top of your other apps, Dendri also shows the step it is on beside its pointer, a ripple for
each click, a trail for each drag, and boxes with a label around what it points out. Clicks
pass straight through all of it and it never takes focus. Screenshots leave Dendri out unless
**Show Dendri in screenshots** is on. Turn the pointer off or change how long boxes stay under
**Show where Dendri points** in Settings, Control.

## Voice

Hold `Ctrl+Alt+V`, or tap the mic in the prompt bar, and talk. Dendri understands you with its
own offline recognizer, Whisper base (MIT), which ships in the `voice` folder and listens for
every language Whisper knows, English best. **Better hearing in every language** in Settings,
Voice downloads Whisper small (about 375 MB) from the release, checked against its SHA-256, which
hears Filipino and other languages much better but takes longer to make out each pause. Each
time you pause, what you said so far is understood and handed over. Settings, General can switch to the speech recognition built into Windows, which
Dendri also uses when the `voice` folder is missing. When you stop talking the
words land in the prompt and are sent; turn that off in Settings, General to review them
first. While Dendri listens it comes out of the screen edge, leans toward the screen with a hand
cupped to its head, its antenna perked and sound arcs flowing in, and its antenna lights up
with your voice: the louder you talk, the brighter the bead and the higher the light climbs. Once you stop it shows its thinking look while it makes out your words, and the rings
around the mic move with your voice too. If Windows' online speech recognition is off, the microphone is blocked, the
microphone stays silent, or Windows hears sound but makes out no words, Dendri says which one,
names the microphone it listened to and opens the right Windows settings page with one click.
The log (`%LOCALAPPDATA%\Cresmar\Dendri\data\logs\dendri.log`) names the microphone and why
each listening session ended.

Dendri does not wait for you to finish. At your first pause after a finished thought it starts on
what you said so far, looking at the screen and planning, and every later phrase is handed to it
as you speak. A pause after words that trail off, such as "open Edge and", waits for the rest, so
a breath mid-sentence is not sent as a request of its own. It only clicks, types or drags once
you stop talking, so half a sentence never turns into an action, and Ask me first still asks. Talking while a task runs adds to that task. Turn this off
with **Start while I'm talking** in Settings, General.

Once you have said something, the conversation goes on without the key. While Dendri works, it
listens for "stop", for a new request that starts with "instead" or "actually", and for a yes or
no to the question it asks before an action. After it answers, it listens a few seconds (six by
default) for your next words. The microphone is never open while Dendri talks, so it does not
hear itself, and the mic badge shows whenever it is open. This uses only Dendri's own offline
recognizer; **Keep talking without the shortcut** in Settings, General turns it off.

You can also talk without a shortcut. Turn on **Talk without a shortcut** in Settings, General,
then say "Hey Dendri" (or a wake phrase of your own) followed by what you need; a short pause
ends it, the same as letting go of the key. This is off by default because it keeps the
microphone open: while it is on, a mic badge sits on Dendri, even when Dendri is tucked into the
screen edge, and the badge pulses harder while Dendri is taking down your words. Dendri's own
recognizer listens for the phrase: the first moments of each thing you say are written down
and compared with it, allowing small slips such as "Dendry", and every check goes to the log
with what was heard, so a phrase that never wakes Dendri shows why. Windows' recognizer listens
instead when the `voice` folder is missing or you picked it in Settings, General.

Dendri talks back. Replies are read aloud as they come in, in Dendri's own young voice, while
Dendri's mouth and antenna move with the sound. The voice runs offline on your PC with no
account or key: it is the Kokoro speech model (Apache-2.0) in the `voice` folder beside the app,
reading English through the pronunciation dictionaries it was trained with. Each sentence is made
whole, so it keeps its natural rise and fall, and every sentence plays into one continuous stream
to the speakers, so there is no gap between them. On a processor that makes the voice slower than
it plays, Dendri waits before it starts until enough is made to say the rest without stopping,
learning from each sentence how fast this PC is, and the log gives each sentence's making time
against its length. The voices that ship
with Windows are in Settings too, and Dendri uses one if the `voice` folder is missing. Code, tables and links stay on
screen, and a long reply stops with "The rest is on screen." Talking to Dendri, pressing `Esc`
twice, the stop shortcut or sending something new cuts it off at once, and nothing is read out
while the microphone is open, so Dendri never hears itself. Replies are written to be heard:
short sentences, a file's name instead of its path, and dates such as 2026-12-21 said as
"December 21st, 2026". Dendri also says the question it asks before an action and what went wrong. Settings, Voice picks voice and text, voice only or text
only, the voice, its speed and volume, and has a sample button. Voice only speaks answers
without a bubble; the bubble still shows when part of an answer is not read out, such as code, a
table, a link or what runs past the spoken length.

Plain requests to open an app, such as "open Spotify" or "buksan mo ang Notepad", Dendri does
itself the moment it hears them, without asking the model: it finds the app on the Start menu and
opens it, as fast as clicking it. Anything more, such as "open Spotify and play my liked songs",
goes to the model, which opens apps the same way in one step instead of through the Start menu
or a terminal command. The Claude Code and Antigravity CLIs are started ahead of the next
request and wait, already loaded, so a request does not wait for them to start. Settings, Models sets how long the model thinks before each step: Quick
(the default) answers fastest and suits desktop tasks, Balanced thinks more and Thorough keeps
the program's own setting.

Settings, Models shows every usage limit each program has, live, with a meter, the share used
and when it resets, read from the same place the program's own usage view reads it: Claude
Code's `/usage` (5-hour, weekly and per-model limits, and extra usage when it is on), Codex's
`/status` limits (its 5-hour and weekly windows, and credits) and Antigravity's `/usage` panel
(5-hour and weekly limits for each model group). Dendri asks each program every minute while the
page is open, and the program you use every 10 minutes and right after each request. An API key
shows the limits its API sends with each reply. Each answer has 25 seconds, and when a program
does not answer in time the page shows the last thing it printed, such as a sign-in or update
message. When a program cannot say, for example Claude
Code signed in with an API key or Codex not signed in, the page says why rather than guessing.
When a limit gets close or is reached, Dendri tells you once, on screen and aloud, with when it
resets.

Follow-ups work the way you would say them. "Open my invoices folder" then "now sort it by
date" sends the conversation along with the new request, so "it" means the folder. There is one
conversation per installation, and it lasts across restarts until you press **Start fresh** in
Settings, General and confirm. The newest exchanges go with each request whole. Older ones are
summed up by your model into one short running summary, asked for in the background after a reply
so no request waits on it, with no tools at all and quick thinking; until that summary exists, or
if asking fails, they go as a digest of clipped lines that say how long ago each was. Either way
requests stay fast and inside every program's limit however long you talk, and the new request
always comes last and wins over anything older. The conversation is saved in `conversation.json` in Dendri's data
folder, stays on this computer and goes only to the program answering the request. Turn it off
with **Remember the conversation**. Facts Dendri should keep for good are memory notes, which
Start fresh leaves alone.

All three shortcuts can be changed in Settings, General. If another app, or a copy of Dendri
that is still running, already owns one, Settings says which and offers a free shortcut you can
switch to with one click. Only one Dendri runs at a time: opening it again brings the running
one forward.

## Memory

The longer you use Dendri, the better it knows how you work. When you tell it something lasting,
such as the folder you keep invoices in or the browser you prefer, the model saves a one-line
note. Before each request, the notes that fit it go along with it, so you don't have to say it
again. Notes stay in `memory.json` in Dendri's data folder, on your computer only.

Dendri never keeps passwords, keys, codes, card or account numbers, screenshots or the
conversation itself; any note that looks like one is refused. Settings, Memory lists every note
for you to edit or delete, has **Forget everything**, and has a switch to stop learning.

## Building from source

You need Rust 1.95 or later. On Windows that also means the MSVC build tools and the Windows
SDK.

```sh
cargo run -p dendri                       # run the app
cargo test --workspace                  # tests
cargo clippy --workspace --all-targets  # lints
cargo build --release -p dendri -p dendri-agent
```

The release build puts `dendri.exe` and `dendri-bridge.exe` in `target/release`. The CLIs start
`dendri-bridge` to reach the screen and input tools, so keep the two files together.

Dendri's own voice and hearing need their models and ONNX Runtime, which are too large for git.
`python tools/voice/fetch.py` downloads them into `assets/voice` (install
`tools/voice/requirements.txt` first, which it uses to shrink the Whisper model), checking each against the
SHA-256 in [assets/voice/voice.toml](assets/voice/voice.toml), where debug builds and the tests
find them; `--into <folder>` fills a `voice` folder to put beside a release build. Every voice
file and voice pack is listed once in that `voice.toml`, and `--packs` rebuilds the packs from
the blends it lists.

On Linux, install the libraries listed in [.github/workflows/ci.yml](.github/workflows/ci.yml)
first.

## License

Apache-2.0. See `LICENSE`.
