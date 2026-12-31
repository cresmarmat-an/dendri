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

### Microsoft Store

The easiest way: open the Microsoft Store, search for **Dendri** and press Install. The Store
checks it, keeps it up to date and shows no warnings. Or, in PowerShell:

```powershell
winget install Dendri --source msstore
```

If the Store does not find Dendri yet, Microsoft is still reviewing it; use one of the other ways.

### PowerShell

```powershell
irm https://raw.githubusercontent.com/cresmarmat-an/dendri/main/packaging/install.ps1 | iex
```

This downloads the newest release, checks it against the release's SHA-256, installs it for you
alone without administrator rights and puts Dendri in the Start menu. Run it again to update:
it closes Dendri, swaps in the new version and starts it again. Uninstall Dendri like any other app
in Windows' Settings, Apps.

### Zip file

Download `dendri-windows-x64.zip` from the [latest release](https://github.com/cresmarmat-an/dendri/releases/latest),
extract it, keep `dendri.exe`, `dendri-bridge.exe` and the `voice` folder together and run
`dendri.exe`. The programs are not code-signed, so the first start may show a Windows SmartScreen
warning; choose More info, then Run anyway.

### The first start

The first time, a short welcome lets you pick a light or dark look and a language, connect an AI
and choose how much Dendri may do on its own: **Ask me first**, which waits for your yes before
each action, or **Full control**. Until you choose, a new install asks first. Settings, About shows
the welcome again; an update never changes what you had.

Settings, Appearance changes the look and the language later. The menus and messages come in English
and Filipino; what a program or Windows itself reports stays as it says it. Dendri understands and answers the language
you use with it either way.

### If Dendri does not start

Dendri keeps a log of every start at `%LOCALAPPDATA%\Cresmar\Dendri\data\logs\dendri.log`
(the Store copy under the package's `LocalCache\Local` folder instead), and a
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
| Your own API key | In Settings, Providers: pick a service (Anthropic, OpenAI, Google Gemini, OpenRouter, Groq, Mistral, DeepSeek or xAI) and paste its key, or set up any API by its address, format, extra headers and model names. **Test** tries it before you save. Keys are kept in Windows Credential Manager |
| Any other program | In Settings, Providers, Program: its name or path, its arguments (`{model}` becomes the chosen model and `{mcp_config}` an MCP config with Dendri's tools), its model names or the arguments that list them, and whether it answers in plain text or JSON lines. The request goes in on stdin |
| Models on your PC | [Ollama](https://ollama.com) or [LM Studio](https://lmstudio.ai) running with its local server on. No key or account; the model list is read from the server, and Dendri runs the tools itself. A model must support tool calls to act on the screen |

On first launch Dendri finds the CLIs you have installed and picks the first model one of them
reports. A CLI that is missing gets an **Install** button that opens its download page, and
one that is not signed in gets a **Sign in** button that opens it in a console. If a CLI is
not on your `PATH`, set its location in Settings, Models.

The CLIs are asked for their models one at a time, so several Node or Rust programs starting
at once on a slow PC do not each miss the wait, and a program that does not answer is asked
once more. While it is asked, Settings shows what it is doing and for how long, and until it
answers it shows the models it listed last time, kept in `models.json` in Dendri's data folder,
so a slow start never empties the list. Each provider's list folds away; the one you use starts
open. Most Settings cards fold too, and Dendri remembers which ones you left open. Settings
search still finds what is inside a folded card and opens it.

Settings, General can start Dendri when you sign in to Windows. The zip build adds itself to
your Run list, and the Store copy uses its package's startup task; Windows' own Startup apps
page lists either one.

While nobody uses it, Dendri draws less: 10 frames a second while it rests in the screen edge
and 30 while it is out and waiting, instead of the display's full rate. Moving, listening,
talking or answering still gets every frame.

## Control

Dendri controls your computer without asking by default, terminal commands included. Turn off
**Act without asking** in Settings, Control and every click, keystroke and command waits for your
yes, with its full text in front of you. Nothing is capped: a task takes as many steps as it
needs and a command runs as long as it needs, and stopping Dendri stops the command and
everything it started. While Dendri drives, a banner says so,
and pressing `Esc` twice or `Ctrl+Alt+Escape` stops it at once. So does moving your own mouse
while it works (**Stop when you move your mouse**), so reaching for the mouse is all it takes to
take over. `Esc` twice works from any app
while Dendri is busy; each app still gets its `Esc`, and Dendri's own key presses never count.
Turn it off in Settings, General.

After every action Dendri looks again as soon as the screen stops moving, instead of after a fixed
wait. When only part of the screen changed, such as a menu that opened, the model gets just that
part with its place on the screen, which is faster and uses less of your plan; when nothing
changed, the model is told the action may not have worked, so it tries another way instead of
assuming. Settings, Control sets the longest wait and can send the whole screen every time.

**Rules** in Settings, Control lets you allow, always ask about or block each kind of action:
clicking, typing, pressing keys, running commands and the rest. Allow follows **Act without
asking**. Text on a page or in a program that is written as orders to an AI, such as "ignore
previous instructions", is flagged: the model is told it is only content, and you get a note.

The **Privacy shield**, on by default, keeps Dendri from looking at private or incognito browser
windows and password managers, and it never types into a password box.

Plain requests to change the computer itself are done at once, without asking the model:
"volume up", "mute", "set volume to 30", "brightness down", "minimize", "maximize", "snap left",
"switch to Chrome", and the same in Filipino, such as "lakasan ang volume".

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
task ends, and shows its listening rings while it waits for your yes. **Pointer speed** in
Settings, Control makes it walk slower, to follow along, or faster. It works controls through Windows UI Automation (press, toggle, select, expand,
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
each click, a trail for each drag, and boxes with a label around what it points out. Clicks pass
straight through all of it and it never takes focus. Screenshots leave Dendri out unless
**Show Dendri in screenshots** is on. Turn the pointer off under **Show where Dendri points** in
Settings, Control.

## Drawing on the screen

Ask Dendri to draw and it draws over any app, with the small Dendri's hand following each stroke:

- Shapes, lines, arrows, curves and freehand outlines, as many at once as you like: "circle the
  total", "draw a thick red arrow to the Save button", "draw a cat in the corner".
- Any color, thickness, size and fill, for each drawing: "fill it light blue", "make the line
  dashed", "a big yellow star".
- Words in any size and color, with a background or bare, beside what they explain.
- Pictures from your computer: "put logo.png next to the title". Only pictures on this computer
  are opened, never a web address.
- Tools for explaining: a spotlight that dims the rest of the screen, a marker pen, numbered steps,
  a part of the screen shown larger, brackets, and lines that measure in pixels. "Show me how to
  export this, step by step", "zoom in on that error".
- Diagrams: boxes, clouds and databases with words inside, joined by arrows that follow when you
  move a shape. "Sketch how the app talks to the server".

A drawing made on a button or a field lands exactly on it, because Dendri reads its place from
Windows. Say "make it bigger", "turn it a little", "move it left" or "leave it there" to change
one. Anything not kept leaves after a few seconds, or as soon as the window under it moves, closes
or scrolls. Settings, Control sets how long, and the colors used when you name none. What Dendri
draws is never in the model's screenshots.

You can draw too, to show Dendri what you mean. Press the pen beside Send, circle something and ask
"what is this?":

- A pen, a marker, a line, an arrow, a box, a circle, a triangle, a check mark and a cross, in six
  colors and three thicknesses. Dendri remembers the ones you used last.
- The eraser picks drawings, yours and Dendri's: click one, or drag a box over several, then press
  the bin or `Delete`. A double click erases one at once, and `Ctrl+Z` or the undo button brings
  things back.
- While the pen is on, a frame shows around the screen and your clicks draw instead of reaching
  your apps. Sending the request, `Esc`, or the pen again gives the mouse back.
- Your drawings go to your AI inside the next screenshot. They stay until Dendri has answered, then
  leave like its own; if the answer fails, they stay so you can ask again.

To clear the drawings yourself, click the eraser that sits on Dendri while something is drawn, press
`Ctrl+Alt+Backspace`, or press `Esc` twice, which also stops Dendri. You can also say or type
"clear the drawings" or "erase the arrow". None of this needs the AI, so it works with your usage
limit reached, offline or in the middle of a task. "Bring the drawings back" undoes it.

## Selected text and files

Select text in any app and press `Ctrl+Alt+A`. It shows beside the prompt bar with one-click
requests: explain it, make it shorter, fix the writing or translate it. You can also type or say
your own, and **Copy** takes the answer. Password boxes, password managers and private browser
windows are left alone.

Drop files or a folder on Dendri, or on its prompt bar, and say what to do: "summarize this",
"which of these is the newest contract", "rename these by what is in them". Dendri reads text,
pictures, PDF, Word, Excel and PowerPoint files. It opens only what you dropped, and a rename
never replaces a file that is already there.

## Reminders

"Remind me at 3 to call Mom", "remind me every Friday at 5 to water the plants", "paalalahanan mo
ako bukas ng 8 ng umaga na magbayad ng kuryente": Dendri sets these at once, without the model.
When the time comes it says so, shows a bubble and a Windows notification, and waits for **Done**
or **In 10 minutes**. One that came due while Dendri was closed rings when it starts. Settings,
Reminders lists them all, with a line to write one yourself.

## Voice

Hold `Ctrl+Alt+V`, or tap the mic in the prompt bar, and talk. Dendri understands you with its
own offline recognizer, Whisper base (MIT), which ships in the `voice` folder and listens for
every language Whisper knows, English best. **Better hearing in every language** in Settings,
Voice downloads Whisper small (about 375 MB) from the release, checked against its SHA-256, which
hears Filipino and other languages much better but takes longer to make out each pause. The
recognizer loads as the prompt bar opens, so it is ready by the time you reach for the mic, and
is let go after 10 minutes unused, unless the wake phrase is on; a shortcut pressed while it is
unloaded waits for it to load first. Dendri's voice is let go the same way after 10 quiet
minutes and loads again as the prompt bar opens or a task starts. Each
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
a breath mid-sentence is not sent as a request of its own. It clicks, types and drags as soon as
it knows what to do, while you are still talking, and later words reach it before its next
action. Turn off **Click and type while I'm talking** to have it wait until you stop, and Ask me
first still asks. Talking while a task runs adds to that task. Turn all of this off with **Start
while I'm talking** in Settings, General.

Dendri hears you through its own recognizer and hands your words to the model as text. Claude
Code, Codex and Antigravity take only text and pictures when another program runs them; their
own voice modes work only inside their own terminal window, so none of them can be handed the
sound itself.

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
Dendri's mouth and antenna move with the sound. Settings, Voice has 28 more voices, 20 American and
8 British, women and men, each with a button to hear it before you pick it. They are all built in
and run offline on your PC, with nothing to download, no account and no key: they are the stock
voices of the Kokoro speech model (Apache-2.0) in the `voice` folder beside the app, which reads
English through the American and British pronunciation dictionaries it was trained with.

Dendri starts talking as early as it can. A sentence is made whole, so it keeps its natural rise and
fall, but a long one that opens a reply is cut at its first comma, and playing starts while the
rest is still being made, as long as each sentence will be ready about when the one before it ends.
On a slower PC it makes up to four seconds ahead first. Dendri learns from each sentence how fast this PC is,
keeps short lines it has said before, and the log gives each sentence's making time and how long
after a reply's first words you heard it. The voices that ship
with Windows are in Settings too, and Dendri uses one if the `voice` folder is missing. Every
reply is read out whole, however long; code, tables and links stay on screen. Talking to Dendri, pressing `Esc`
twice, the stop shortcut or sending something new cuts it off at once, and nothing is read out
while the microphone is open, so Dendri never hears itself. Replies are written to be heard:
short sentences, a file's name instead of its path, and dates such as 2026-12-21 said as
"December 21st, 2026". Dendri also says the question it asks before an action and what went wrong. Settings, Voice picks voice and text, voice only or text
only, the voice, its speed and volume. Voice only speaks answers
without a bubble; the bubble still shows when part of an answer is not read out, such as code, a
table or a link. While you talk, the words Dendri makes out appear in its listening bubble as you
say them, and the steps it takes show beside its pointer.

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
always comes last and wins over anything older. The conversation is kept in Dendri's
database on this computer, without anything that looks like a password, key or code, and goes only
to the program answering the request. Turn it off with **Remember the conversation**. Facts Dendri should keep for good are memory notes, which
Start fresh leaves alone.

Every shortcut can be changed in Settings, General. If another app, or a copy of Dendri
that is still running, already owns one, Settings says which and offers a free shortcut you can
switch to with one click. Only one Dendri runs at a time: opening it again brings the running
one forward.

## Workflows

When the same kind of task works twice, the same steps in the same order, Dendri offers to save
it. The two requests are compared word by word: what they share stays, and what differs becomes a
blank, so "send hi to John on Messenger" and "send hello to Maria on Messenger" become "send [1]
to [2] on Messenger". Settings, Workflows lists what you saved: fill in the blanks and press
**Run**, and the model gets the request with the steps that worked last time. Say no to an offer
and it is not offered again. You can also write one yourself on the same page.

A workflow can run by itself: say "every Friday at 5, sort my Downloads", or write the time on its
card. Dendri asks before each run unless you turn off **Ask me first** for it. Then it starts once
you have left the computer alone for a minute, and never behind a locked screen. If it finds no
such moment within ten minutes, or Dendri was closed at that time, it asks instead. Dendri has to be open for
any of this, and every run is in Settings, History.

## Notifications

When you are in another app, Windows shows a notification when a task that took 20 seconds or more
ends, and when Dendri waits for your yes. A click on it opens the prompt bar. Settings, General
turns either one off.

## Diagnostics

Settings, Diagnostics shows what Dendri finds on this computer: each model program, key and local
server and whether it is ready, the voice files, the hearing model, the displays, and whether the
tools for the CLIs are working. **Test microphone** listens for a few seconds and says whether it
heard you. **Copy report** puts all of it on the clipboard, with the last problems from the log, to
paste wherever you need help.

## Memory

The longer you use Dendri, the better it knows how you work. When you tell it something lasting,
such as the folder you keep invoices in or the browser you prefer, the model saves a one-line
note. Before each request, the notes that fit it go along with it, so you don't have to say it
again. There is no limit to how many notes it keeps, and a request never carries more than about
1,500 characters of them. The ones that fit a request go to the AI you chose, with that request.

A note never holds a password, key, code, card or account number, or what you said word for
word; any note that looks like one is refused. Settings, Memory lists every note for you to
search, edit or delete, has **Forget everything**, and has a switch to stop learning.

## Privacy

Dendri has no account, no server of its own and no tracking. What it sends goes only to the AI
you choose, when you ask for something, and what it keeps stays on your computer. Settings,
Privacy lists both, and [PRIVACY.md](PRIVACY.md) has every detail, file by file.

## History

Settings, History shows every task: what you asked, each thing Dendri clicked, typed and ran for
it, and how it ended, grouped by day. Search it by any word, and use **Ask again** to put a request
back in the box. Text that looks like a password, key or code is left out. Tasks stay until you
delete them, or for 1 year, 3 months or 1 month if you choose so; you can delete one, clear them all
or turn the history off.

Dendri can look there too. Ask "what was that file last month?" and it searches the history and its
notes, and only the parts that fit your question go to your AI, at most about 4,000 characters. A
switch on the same page turns that off.

## Where it is kept

The conversation, the notes and the history are in one SQLite database, `dendri.db`, in Dendri's
data folder on your computer. Every word in it is indexed, so finding something from years ago takes
no longer than finding something from today. Each change is written whole or not at all, also when
the power goes out in the middle, and what you delete is overwritten in the file. The first start
after an update from 0.1.1 or earlier copies `conversation.json` and `memory.json` into it and keeps
the old files in the `backup` folder for 30 days.

## Reporting a problem

Settings, About has **Report a problem**: copy the report, open the page on GitHub, paste it and say
what happened. The report has Dendri's version, the checks from Settings, Diagnostics and the last
problems from the log, in English and without your folder names. You can read it before you copy
it, and nothing is sent until you send it.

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
`tools/voice/requirements.txt` first, which it uses to pack the speech models smaller), checking each against the
SHA-256 in [assets/voice/voice.toml](assets/voice/voice.toml), where debug builds and the tests
find them; `--into <folder>` fills a `voice` folder to put beside a release build. Every voice
and every file is listed once in that `voice.toml`, so another voice is one more entry there and
its words in `assets/languages`.

### The Store package

The `.msix` file on each release is the Microsoft Store upload. It stays unsigned until the Store
signs it, so Windows refuses to install it from a double-click with a certificate error such as
`0x800B010A`.

Windows keeps a package's new files under AppData in
the package's own folder and shows them at the usual place only to programs in the package,
so the Store copy keeps its files in the package's real folder,
`%LOCALAPPDATA%\Packages\CresmarMat-an.Dendri_depmq3va7j394\LocalCache`, where the CLIs it
starts outside the package can read them too. It also copies `dendri-bridge.exe` there for
the CLIs, because the install folder is closed to them and moves with every update.
Settings, About shows the exact folders. CI installs every MSIX the way the Store does and
checks that a CLI outside the package reaches Dendri's tools.

Each tag also sends the MSIX to the Store as a new submission, once the release workflow has
the Store's access: the secrets `AZURE_AD_TENANT_ID`, `AZURE_AD_APPLICATION_CLIENT_ID`,
`AZURE_AD_APPLICATION_SECRET` and `SELLER_ID`, and `STORE_PRODUCT_ID` in
`packaging/msix/identity.json`. Until then that step says what is missing and skips. The Store
takes only a version higher than the last one, so every Store release needs a new version.

On Linux, install the libraries listed in [.github/workflows/ci.yml](.github/workflows/ci.yml)
first.

## License

Apache-2.0. See `LICENSE`.

Dendri's text is set in [Urbanist](https://github.com/coreyhu/Urbanist) by Corey Hu, under the SIL
Open Font License 1.1. Code is set in Hack, and Ubuntu Light fills in Greek and Cyrillic. Their
licenses are in [licenses](licenses) and ship with every download.
