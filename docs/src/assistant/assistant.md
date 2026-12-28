# AI Assistant

The assistant answers questions about your tune, your logs and what the engine is doing, and proposes changes. It uses your own AI account, or a model running on your computer.

![Proposals from the assistant, accepted or rejected one by one.](../screenshots/assistant-review.png)

**An AI can be confidently wrong.** A bad fuel or ignition value can damage an engine. Read each proposal as you would one from a stranger on a forum.

## Setting it up

In **Settings › AI Assistant**:

1. Read the risk and accept it.
2. Pick a provider: Anthropic, OpenAI, Google, another service that speaks OpenAI's language, or Ollama and LM Studio, which run on your computer.
3. Paste the API key, or sign in. Keys go into the system's keychain, never into the project. On Linux that is the desktop's keyring, such as GNOME Keyring or KWallet. If there is none, the key is kept in LibreTune's settings file as plain text, and this page says so.
4. Choose what it may do:
   - **Read only** looks and explains, and proposes nothing.
   - **Propose tune changes** is for tables.
   - **Propose configuration changes** adds settings and Lua scripts.

What you ask, and the parts of the tune and logs it reads, go to the provider you picked. With Ollama or LM Studio on this computer, they stay here.

## Asking

⌘I (Ctrl+I) opens it at the side of the window. **Ask** on a table starts a question about that table. While it works, it says what it is reading; **Stop** ends it.

Good questions are narrow ones: "Is there a dip in the VE table around 3000 rpm?" gets a better answer than "tune my car".

## Its proposals

Each one shows the old value and the new, and a warning if it is large or risky. A change to many cells at once lists every cell. Accept or reject them one at a time, then press **Apply**. That writes to the ECU's working memory and saves a restore point first. Undo takes it back. **It never burns.**

One proposal can move a number by at most 10 units or 20 % of its value now, whichever is less, and never out of the range the ECU definition gives that table or setting. If the assistant asks for more, the change is cut back and the review says so: "Asked for 95.0; kept to 10 units per change". Ask again for the next step. The limits don't apply to a choice from a list, such as an injector layout.

A setting marked **Dangerous** can hurt the engine or its wiring when it's wrong: a pin, the trigger, a rev or boost limit, dwell, a sensor, or any choice from a list. LibreTune goes by what the ECU definition says about the setting, and by caution where it says little. **Accept All** leaves these out; accept each one yourself.

The limits are checked again when you press **Apply**. If the tune has changed since and a change would now go past them, or would no longer write the values you were shown, it is left out and the chat says why.

Chats are kept with the project.
