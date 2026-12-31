# Dendri privacy policy

Effective December 27, 2026

Dendri is a desktop app for Windows made by Cresmar Mat-an. This policy says what Dendri does with your information. The short version: Dendri has no account, no servers of its own and no analytics. What it keeps stays on your PC. What it sends goes only to the AI model service you choose, when you ask Dendri to do something.

## What Dendri sends, and to whom

Dendri needs an AI model to work, and you choose which one in Settings > Models. When you make a request, Dendri sends it to that model, together with:

- screenshots of your screen, or of the part that changed, with what you drew on it, taken while it works on your request;
- a list of the controls in the window you are using (their names and positions), read from Windows UI Automation;
- the recent conversation, and an older part summed up in a few lines;
- the memory notes that fit the request;
- when you ask about something from before, the parts of earlier tasks and notes that fit your question, at most about 4,000 characters. Turn this off with Let Dendri look things up here in Settings > History;
- text you selected and asked about, and the contents of files you dropped on Dendri;
- the results of actions it took, such as the output of a terminal command.

Where this goes depends on your choice:

- **Claude Code, Codex or Antigravity CLI:** Dendri passes the request to the program installed on your PC, which sends it to its maker (Anthropic, OpenAI or Google) under your account with them.
- **Your own API key:** Dendri sends the request straight to the service the key belongs to (Anthropic, or the OpenAI-compatible service you set up).
- **Ollama or LM Studio:** the request goes to the server running on your own PC and does not leave it, unless you have set that server up to use another computer.

Those services handle your data under their own privacy policies and terms, not this one. Read them before you choose one.

Dendri does not send anything to Cresmar Mat-an, and does not sell or share your information with anyone else.

## Your voice

When you talk to Dendri, the microphone audio is turned into text on your PC by Dendri's own speech recognizer. The audio is not saved and not sent anywhere; only the text goes to your model as part of the request.

If you choose Windows speech recognition in Settings > General, or Dendri's own recognizer files are missing, Windows does the recognizing instead, and Windows online speech recognition sends the audio to Microsoft under Microsoft's privacy terms.

If you turn on the wake phrase, the microphone stays open while it is on, and a mic badge shows on Dendri the whole time. What it hears is checked on your PC for the phrase and is not sent anywhere until you make a request.

## What Dendri keeps on your PC

- **Settings** in `settings.toml`, in `%APPDATA%\Cresmar\Dendri\config`, including any workflows you save and when they run.
- **Your saved data** in one database, `dendri.db`, in `%LOCALAPPDATA%\Cresmar\Dendri\data`. The next three are in it. What you delete is overwritten in the file, not only hidden. If the file is ever damaged, Dendri starts a new one, sets the damaged one aside as `dendri.damaged.db` and deletes it the next time you delete anything.
- **The conversation**, so follow-ups make sense. Text that looks like a password, key or code is used while Dendri is open and never written down. Start fresh in Settings > General deletes the conversation, and you can turn off Remember the conversation.
- **Memory notes**: short notes about how you like things done. Dendri refuses to keep passwords, keys, codes, card or account numbers, screenshots or what you said word for word. Settings > Memory lets you search, edit or delete every note, forget everything, or stop learning.
- **History**: what you asked, what Dendri did for it step by step, when, and how it ended. Text that looks like a password, key or code is left out. It stays until you delete it, unless you choose 1 year, 3 months or 1 month. Settings > History lets you search it, delete one task or all of them, or turn it off.
- **A backup from an earlier version**, in the `backup` folder beside it. Dendri 0.1.1 and earlier kept the conversation and the notes in `conversation.json` and `memory.json`. Dendri copies them into the database and keeps the old files for 30 days. Start fresh deletes the first at once, and changing, deleting or forgetting notes deletes the second.
- **Reminders** in `reminders.json` in the same folder, until they are done or you delete them.
- **Logs** in `%LOCALAPPDATA%\Cresmar\Dendri\data\logs` (`dendri.log` and the one from the run before). They record what Dendri did, timings and errors, and, while the wake phrase is on, up to the first 60 characters of what it heard when checking for the phrase. Logs stay on your PC; they are shared only if you send them to someone yourself.
- **API keys** in Windows Credential Manager, protected by your Windows account. Dendri does not write them to any file.

Screenshots are kept in memory only while they are sent to your model, and are never saved to disk by Dendri. The same goes for text you select to ask about; Dendri may copy it through the clipboard for a moment and then puts back what was there.

If you install from the Microsoft Store, Windows may keep these folders inside Dendri's app package folder instead. Uninstalling Dendri removes them there.

## Other connections

- **Better hearing:** if you choose it in Settings > Voice, Dendri downloads a larger speech model from Dendri's release page on GitHub and checks it before use. GitHub sees the download like any other.
- **Install and sign-in buttons** open the maker's own page in your browser, or the CLI in a console.
- **Report a problem** in Settings > About opens a new issue on Dendri's GitHub page in your browser. Dendri copies a report for you to paste and shows it to you first; nothing is sent until you submit the issue yourself.
- **Usage limits** in Settings > Models are read from the CLIs and API services you use, the same way their own usage views read them.

## Your control

You can stop Dendri at any time with Esc twice, Ctrl+Alt+Escape or by moving your mouse, and you can make it ask before every click, keystroke and command in Settings > Control. To remove everything Dendri keeps, delete the folders above and remove the Dendri entries from Windows Credential Manager. Uninstalling the Microsoft Store copy removes the folders for you; uninstalling any other copy leaves them, so your notes are there if you install it again.

## Children

Dendri is not made for children under 13 and does not knowingly collect their information.

## Changes

If this policy changes, the new version will be posted at this address with a new date.

## Contact

Questions about this policy: open an issue at https://github.com/cresmarmat-an/dendri/issues.
