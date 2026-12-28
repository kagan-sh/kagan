# `kg`

This page is generated from `kg --help`.

Every command accepts `--json`. A failure prints the error and exits non-zero. `kg mcp` is how the agent connects. You rarely type it.

## `kg`

```text
kagan

Usage: kg [OPTIONS] [COMMAND]

Commands:
  mcp           Serve a thread's agent tools to its agent over stdio MCP
  host          Run and manage the local host service
  connect       Pair with a host from its pairing URI, or connect to an address
  status        Current thread context and plugin warnings
  guide         Concepts and command chapters
  skill         Find, read and create skills
  open          Open a window
  thread        Threads
  automation    A named text, a program line, and a time, that starts a thread in a chosen folder
  project       Projects
  program       Programs a new thread can run, as the new-thread picker lists them
  environment   Environments
  env           Environment variables every program kagan starts gets, global or per project
  plugin        Plugins
  sidebar       Projects, sections and threads as the sidebar shows them
  section       Named groups threads are filed under
  saved-prompt  Saved prompts: stored text the person can send
  theme         Read or change appearance
  settings      The settings page in the window
  window        The application menu and the window
  surface       Plugin surfaces in the window
  keymap        Keyboard shortcuts: built-in ones and plugin commands
  preference    Read or save a preference: confirm-archive, agent-integration, allow-native-subagents, default-acp-mode, notify, plugin-status, plugin-safe-mode, update-check, usage-limits, branch-prefix, font-ui, font-terminal, terminal-copy-on-select, terminal-links-browser, chat-links-browser, density, setup-guide, sidebar-order, sidebar-hide-empty-projects, sidebar-unread-first, sidebar-compact-rows, drawer-default-open, activity-strip-visible, delete-archived, delete-archived-days, terminal-font-size, review-viewed, rail-hidden, slot.threads, slot.review and slot.chat (set from the window or with kg plugin use), or one window's `<window>.left-sidebar`, `<window>.left-width`, `<window>.right-width`, `<window>.review-wrap` and `<window>.review-split`, where `<window>` is a window id such as main
  instructions  Agent rules: the global rules, or one project's, that a thread's program is told
  ui            Native window for QA and agents
  notify        System notifications
  browser       The Browser tab's page, driven by this thread
  diff          A thread environment's diff. Reads git and never writes the worktree
  preview       One file in the Preview tab, read-only
  diagnostics   Write a local diagnostics file
  update        Check for a newer kagan
  usage         Provider usage limits, read live from each signed-in provider when the `usage-limits` preference is on
  help          Print this message or the help of the given subcommand(s)

Options:
      --json
          Print compact JSON; failures print the error envelope

      --connect <TARGET>
          Send commands to a socket path or 127.0.0.1:<port>

      --host <ALIAS>
          Send commands to a paired host alias

      --safe-mode
          Start kagan with plugins paused and built-in views; grants and data are kept

  -h, --help
          Print help

  -V, --version
          Print version
```

## `kg help`

```text
Print this message or the help of the given subcommand(s)

Usage: kg help [COMMAND]...

Arguments:
  [COMMAND]...
          Print help for the subcommand(s)
```

## `kg mcp`

```text
Serve a thread's agent tools to its agent over stdio MCP

Usage: kg mcp [OPTIONS] --thread <THREAD>

Options:
      --json
          Print compact JSON; failures print the error envelope

      --thread <THREAD>
          

      --connect <TARGET>
          Send commands to a socket path or 127.0.0.1:<port>

      --host <ALIAS>
          Send commands to a paired host alias

      --safe-mode
          Start kagan with plugins paused and built-in views; grants and data are kept

  -h, --help
          Print help
```

## `kg host`

```text
Run and manage the local host service

Usage: kg host [OPTIONS] <COMMAND>

Commands:
  run        Run the headless host
  install    Install the user-level host service
  uninstall  Stop and remove the user-level host service
  start      Start the installed host service
  stop       Stop the installed host service
  status     Show whether the local host socket and service are available
  token      Print the host token, or rotate it
  pair       Create a pairing URI for a new device
  devices    List paired devices
  revoke     Revoke a paired device and disconnect its sessions
  help       Print this message or the help of the given subcommand(s)

Options:
      --json
          Print compact JSON; failures print the error envelope

      --connect <TARGET>
          Send commands to a socket path or 127.0.0.1:<port>

      --host <ALIAS>
          Send commands to a paired host alias

      --safe-mode
          Start kagan with plugins paused and built-in views; grants and data are kept

  -h, --help
          Print help
```

## `kg host run`

```text
Run the headless host

Usage: kg host run [OPTIONS]

Options:
      --listen <PORT>
          Listen on 127.0.0.1:<port> (0 picks a free port)

  -h, --help
          Print help
```

## `kg host install`

```text
Install the user-level host service

Usage: kg host install [OPTIONS]

Options:
      --listen <PORT>
          Pass --listen <port> to the installed host

  -h, --help
          Print help
```

## `kg host uninstall`

```text
Stop and remove the user-level host service

Usage: kg host uninstall

Options:
  -h, --help
          Print help
```

## `kg host start`

```text
Start the installed host service

Usage: kg host start

Options:
  -h, --help
          Print help
```

## `kg host stop`

```text
Stop the installed host service

Usage: kg host stop

Options:
  -h, --help
          Print help
```

## `kg host status`

```text
Show whether the local host socket and service are available

Usage: kg host status

Options:
  -h, --help
          Print help
```

## `kg host token`

```text
Print the host token, or rotate it

Usage: kg host token [OPTIONS]

Options:
      --rotate
          Replace the token with a new one

  -h, --help
          Print help
```

## `kg host pair`

```text
Create a pairing URI for a new device

Usage: kg host pair [OPTIONS]

Options:
      --label <NAME>
          Label for the paired device

      --code
          Also print a 6-digit pairing code

  -h, --help
          Print help
```

## `kg host devices`

```text
List paired devices

Usage: kg host devices

Options:
  -h, --help
          Print help
```

## `kg host revoke`

```text
Revoke a paired device and disconnect its sessions

Usage: kg host revoke <DEVICE_ID>

Arguments:
  <DEVICE_ID>
          Device id shown by `kg host devices`

Options:
  -h, --help
          Print help
```

## `kg connect`

```text
Pair with a host from its pairing URI, or connect to an address

Usage: kg connect [OPTIONS] <URI_OR_ADDR>

Arguments:
  <URI_OR_ADDR>
          A kagan://pair?... URI or host address

Options:
      --alias <NAME>
          Save this host under an alias

      --json
          Print compact JSON; failures print the error envelope

      --connect <TARGET>
          Send commands to a socket path or 127.0.0.1:<port>

      --host <ALIAS>
          Send commands to a paired host alias

      --safe-mode
          Start kagan with plugins paused and built-in views; grants and data are kept

  -h, --help
          Print help
```

## `kg status`

```text
Current thread context and plugin warnings

Usage: kg status [OPTIONS]

Options:
      --json
          Print compact JSON; failures print the error envelope

      --thread-id <THREAD_ID>
          [env: KG_THREAD_ID=]

      --connect <TARGET>
          Send commands to a socket path or 127.0.0.1:<port>

      --project-id <PROJECT_ID>
          [env: KG_PROJECT_ID=]

      --environment-id <ENVIRONMENT_ID>
          [env: KG_ENVIRONMENT_ID=]

      --host <ALIAS>
          Send commands to a paired host alias

      --safe-mode
          Start kagan with plugins paused and built-in views; grants and data are kept

  -h, --help
          Print help
```

## `kg guide`

```text
Concepts and command chapters

Usage: kg guide [OPTIONS] [CHAPTER]

Arguments:
  [CHAPTER]
          [possible values: threads, projects, environments, plugins, skills, ui, customize, json]

Options:
      --json
          Print compact JSON; failures print the error envelope

      --connect <TARGET>
          Send commands to a socket path or 127.0.0.1:<port>

      --host <ALIAS>
          Send commands to a paired host alias

      --safe-mode
          Start kagan with plugins paused and built-in views; grants and data are kept

  -h, --help
          Print help
```

## `kg skill`

```text
Find, read and create skills

Usage: kg skill [OPTIONS] <COMMAND>

Commands:
  open    Show the skills page, opening the window if it is closed
  start   Show the skills page with the New skill box open
  list    List skills
  show    Show one skill
  files   List a skill's files
  new     Create a skill
  add     Add a skill from a folder
  update  Replace a user or project skill's SKILL.md text
  remove  Remove a skill
  help    Print this message or the help of the given subcommand(s)

Options:
      --json
          Print compact JSON; failures print the error envelope

      --connect <TARGET>
          Send commands to a socket path or 127.0.0.1:<port>

      --host <ALIAS>
          Send commands to a paired host alias

      --safe-mode
          Start kagan with plugins paused and built-in views; grants and data are kept

  -h, --help
          Print help
```

## `kg skill open`

```text
Show the skills page, opening the window if it is closed

Usage: kg skill open

Options:
  -h, --help
          Print help
```

## `kg skill start`

```text
Show the skills page with the New skill box open

Usage: kg skill start

Options:
  -h, --help
          Print help
```

## `kg skill list`

```text
List skills

Usage: kg skill list [OPTIONS]

Options:
      --project-id <PROJECT_ID>
          Project whose skills to include
          
          [env: KG_PROJECT_ID=]

  -h, --help
          Print help
```

## `kg skill show`

```text
Show one skill

Usage: kg skill show [OPTIONS] <NAME>

Arguments:
  <NAME>
          Skill name

Options:
      --project-id <PROJECT_ID>
          Project whose skills to include
          
          [env: KG_PROJECT_ID=]

  -h, --help
          Print help
```

## `kg skill files`

```text
List a skill's files

Usage: kg skill files [OPTIONS] <NAME>

Arguments:
  <NAME>
          Skill name

Options:
      --project-id <PROJECT_ID>
          Project whose skills to include
          
          [env: KG_PROJECT_ID=]

  -h, --help
          Print help
```

## `kg skill new`

```text
Create a skill

Usage: kg skill new [OPTIONS] <NAME>

Arguments:
  <NAME>
          Skill name, lowercase and hyphenated

Options:
      --project
          Create it in the project folder instead of the user folder

      --template <TEMPLATE>
          What the new SKILL.md starts with

          Possible values:
          - blank:         A placeholder to fill in
          - review-pr:     Review a pull request
          - release-notes: Write release notes
          - debug-test:    Debug a failing test
          
          [default: blank]

      --project-id <PROJECT_ID>
          Project whose skills to include
          
          [env: KG_PROJECT_ID=]

  -h, --help
          Print help (see a summary with '-h')
```

## `kg skill add`

```text
Add a skill from a folder

Usage: kg skill add [OPTIONS] <PATH>

Arguments:
  <PATH>
          Folder to read the skill from

Options:
      --project
          Add it to the project folder instead of the user folder

      --project-id <PROJECT_ID>
          Project whose skills to include
          
          [env: KG_PROJECT_ID=]

  -h, --help
          Print help
```

## `kg skill update`

```text
Replace a user or project skill's SKILL.md text

Usage: kg skill update [OPTIONS] <NAME> <TEXT>

Arguments:
  <NAME>
          Skill name

  <TEXT>
          The whole SKILL.md, frontmatter included

Options:
      --project-id <PROJECT_ID>
          Project whose skills to include
          
          [env: KG_PROJECT_ID=]

  -h, --help
          Print help
```

## `kg skill remove`

```text
Remove a skill

Usage: kg skill remove [OPTIONS] <NAME>

Arguments:
  <NAME>
          Skill name

Options:
      --project-id <PROJECT_ID>
          Project whose skills to include
          
          [env: KG_PROJECT_ID=]

  -h, --help
          Print help
```

## `kg open`

```text
Open a window

Usage: kg open [OPTIONS]

Options:
      --json
          Print compact JSON; failures print the error envelope

      --connect <TARGET>
          Send commands to a socket path or 127.0.0.1:<port>

      --host <ALIAS>
          Send commands to a paired host alias

      --safe-mode
          Start kagan with plugins paused and built-in views; grants and data are kept

  -h, --help
          Print help
```

## `kg thread`

```text
Threads

Usage: kg thread [OPTIONS] <COMMAND>

Commands:
  get                   Show a thread
  list                  List threads
  run                   Start a thread that runs a program in its folder
  stop                  Stop the program (`--self` for the thread that runs it)
  cancel                Cancel the agent's reply; an ACP thread's agent keeps running (`--self` for the thread that runs it)
  input                 Type into the program's terminal, or send a prompt to a chat's agent
  resize                Resize the program's terminal
  screen                The program's screen as ANSI escape sequences; use `--scrollback` for plain text
  scroll                Scroll the program's view back into its history, or forward with a negative count
  select                Select text on the program's screen from a cell, counted from the top left
  copy                  The text selected on the program's screen
  report                Send mouse-report bytes to the program, as decimal byte values such as `27 91 77 32 128 33`. Unlike `input`, it keeps a scrolled view where it is
  paste                 Paste text into the program, bracketed when the program asks for that
  send                  Type text into the program and press Enter
  queue                 Messages waiting for the agent's reply to end, in the order they send
  unqueue               Remove a waiting message, so it is never sent
  edit-queued           Change the text of a waiting message
  steer                 Send text now: cancel the agent's reply and send it as the next message. Without it, a send while the reply runs waits its turn
  edit-sent             Edit one of your sent chat messages and run it again from there. The replies after it leave the thread and the folder keeps every change they made. Offered only where the agent can fork before that message
  continue              Continue the conversation in a new thread in the same folder: the agent's own fork of it, up to the end of the reply at `--after`, or all of it
  terminal              Extra terminals: login shells in the thread's folder. To paste, type, or read an extra terminal (such as Terminal 1), pass `--terminal <N>` to `thread paste`, `thread input`, or `thread screen`
  details               The thread's folder, program, branch, base branch and last commits, read from git without fetching
  links                 http and https links printed in the thread's terminals: the program's, then each extra one. A link printed again moves to the end
  option                Choose one of the agent's modes or options, as the thread lists them
  archive               Archive a thread (`--self` for the thread that runs it; a named id equal to `KG_THREAD_ID` also needs `--self`)
  unarchive             Bring back an archived thread
  delete                Delete a thread and its history for good (`--self` for the thread that runs it)
  delete-archived       Delete each archived thread and its history for good
  delete-archived-many  Delete the archived threads it names, and their history for good
  set-pinned            Pin or unpin a thread
  notify                When this thread posts a system notification: default follows the global level, all, asks (only when it asks you), or muted
  rename                Rename a thread
  move                  Move a thread to another project; its history and children stay, and a thread out of Personal takes that project's folder
  parent                Attach a thread under another thread, or detach it with `--clear`
  mark-read             Mark a thread read
  metadata              A plugin's metadata on a thread
  set-metadata          Set a plugin's metadata on a thread
  events                A thread's events
  wait-event            Wait for an event
  wait                  Wait until a reply ends, the program ends, or the time is up
  ask                   Ask the person a question and wait for their answer. The answer is the chosen option's text, or the text typed under Other; a cancelled question answers `cancel`
  start-again           Run a stopped or recovered thread's program again, in its folder. A resting thread does this when it is shown or sent text
  wake                  
  tools                 Agent tools offered to the thread, with plugin instructions
  files                 The thread folder's files, as paths relative to it: tracked, and untracked unless ignored
  call-tool             Call an agent tool as the thread
  interactions          Pending interactions waiting for an answer
  search                Threads whose title or kept terminal lines hold the text, ignoring case. Hidden threads are left out
  help                  Print this message or the help of the given subcommand(s)

Options:
      --json
          Print compact JSON; failures print the error envelope

      --connect <TARGET>
          Send commands to a socket path or 127.0.0.1:<port>

      --host <ALIAS>
          Send commands to a paired host alias

      --safe-mode
          Start kagan with plugins paused and built-in views; grants and data are kept

  -h, --help
          Print help
```

## `kg thread get`

```text
Show a thread

Usage: kg thread get <ID>

Arguments:
  <ID>
          [env: KG_THREAD_ID=]

Options:
  -h, --help
          Print help
```

## `kg thread list`

```text
List threads

Usage: kg thread list [OPTIONS]

Options:
      --project-id <PROJECT_ID>
          [env: KG_PROJECT_ID=]

      --archived <ARCHIVED>
          [possible values: true, false]

      --limit <LIMIT>
          

      --before <BEFORE>
          

  -h, --help
          Print help
```

## `kg thread run`

```text
Start a thread that runs a program in its folder

Usage: kg thread run [OPTIONS] --project-id <PROJECT_ID> --program <PROGRAM>

Options:
      --project-id <PROJECT_ID>
          [env: KG_PROJECT_ID=]

      --program <PROGRAM>
          The program to run, such as `claude`, `codex`, or a command the person types. Words split on spaces; single or double quotes keep spaces together

      --link <LINK>
          What runs the program: a terminal, or the agent's own ACP connection on its stdin and stdout

          Possible values:
          - terminal: A pty: the program draws its own screen
          - acp:      The agent protocol on the program's stdin and stdout; the center shows the transcript
          
          [default: terminal]

      --title <TITLE>
          

      --environment <ENVIRONMENT>
          project-default, `project-on:checkout:<branch>`, `project-on:new:<base>`, personal, `worktree[:<base>[:<branch>]]`, or `reuse:<environment-id>`
          
          [default: worktree]

      --visibility <VISIBILITY>
          [possible values: visible, hidden]

      --parent-thread-id <PARENT_THREAD_ID>
          

      --quiet
          With a parent, record no outcome for it and type no note into its terminal when this thread's turn ends, asks the person, exits or fails

      --lifecycle-owner-thread-id <LIFECYCLE_OWNER_THREAD_ID>
          

      --option <ID=VALUE>
          One of the agent's own options to set before its first message, as id=value such as `model=...` or `effort=...`; repeat for each. A value the agent does not offer fails the run

      --prompt <PROMPT>
          The first prompt for a chat thread, sent after its options; a terminal thread refuses it

      --prompt-file <PATH>
          Read the first prompt from this path, or `-` for stdin

      --plugin-id <PLUGIN_ID>
          The plugin whose metadata this is

      --metadata <JSON>
          The metadata as JSON

  -h, --help
          Print help (see a summary with '-h')
```

## `kg thread stop`

```text
Stop the program (`--self` for the thread that runs it)

Usage: kg thread stop [OPTIONS] <ID>

Arguments:
  <ID>
          The thread. Required unless `--self` is given
          
          [env: KG_THREAD_ID=]

Options:
      --self
          Act on the thread that runs this command, from KG_THREAD_ID

  -h, --help
          Print help
```

## `kg thread cancel`

```text
Cancel the agent's reply; an ACP thread's agent keeps running (`--self` for the thread that runs it)

Usage: kg thread cancel [OPTIONS] <ID>

Arguments:
  <ID>
          The thread. Required unless `--self` is given
          
          [env: KG_THREAD_ID=]

Options:
      --self
          Act on the thread that runs this command, from KG_THREAD_ID

  -h, --help
          Print help
```

## `kg thread input`

```text
Type into the program's terminal, or send a prompt to a chat's agent

Usage: kg thread input [OPTIONS] <ID> <TEXT>

Arguments:
  <ID>
          [env: KG_THREAD_ID=]

  <TEXT>
          

Options:
      --terminal <TERMINAL>
          An extra terminal, by its number; the program's terminal when left out

  -h, --help
          Print help
```

## `kg thread resize`

```text
Resize the program's terminal

Usage: kg thread resize [OPTIONS] <ID> <COLS> <ROWS>

Arguments:
  <ID>
          [env: KG_THREAD_ID=]

  <COLS>
          

  <ROWS>
          

Options:
      --terminal <TERMINAL>
          An extra terminal, by its number; the program's terminal when left out

  -h, --help
          Print help
```

## `kg thread screen`

```text
The program's screen as ANSI escape sequences; use `--scrollback` for plain text

Usage: kg thread screen [OPTIONS] <ID>

Arguments:
  <ID>
          [env: KG_THREAD_ID=]

Options:
      --terminal <TERMINAL>
          An extra terminal, by its number; the program's terminal when left out

      --scrollback
          Every kept line, as plain text

      --lines <LINES>
          Last rows of that scrollback, from 1 to 10000. Refused without `--scrollback`

  -h, --help
          Print help
```

## `kg thread scroll`

```text
Scroll the program's view back into its history, or forward with a negative count

Usage: kg thread scroll [OPTIONS] <ID> <LINES>

Arguments:
  <ID>
          [env: KG_THREAD_ID=]

  <LINES>
          Lines up into the history; negative moves back down

Options:
      --terminal <TERMINAL>
          An extra terminal, by its number; the program's terminal when left out

  -h, --help
          Print help
```

## `kg thread select`

```text
Select text on the program's screen from a cell, counted from the top left

Usage: kg thread select [OPTIONS] <ID> <MODE> <COLUMN> <ROW>

Arguments:
  <ID>
          [env: KG_THREAD_ID=]

  <MODE>
          [possible values: simple, word, line, block, extend]

  <COLUMN>
          From the left, starting at 0

  <ROW>
          From the top, starting at 0

Options:
      --terminal <TERMINAL>
          An extra terminal, by its number; the program's terminal when left out

      --right
          The right half of the cell

  -h, --help
          Print help
```

## `kg thread copy`

```text
The text selected on the program's screen

Usage: kg thread copy [OPTIONS] <ID>

Arguments:
  <ID>
          [env: KG_THREAD_ID=]

Options:
      --terminal <TERMINAL>
          An extra terminal, by its number; the program's terminal when left out

  -h, --help
          Print help
```

## `kg thread report`

```text
Send mouse-report bytes to the program, as decimal byte values such as `27 91 77 32 128 33`. Unlike `input`, it keeps a scrolled view where it is

Usage: kg thread report [OPTIONS] <ID> [BYTES]...

Arguments:
  <ID>
          [env: KG_THREAD_ID=]

  [BYTES]...
          Decimal byte values, 0 to 255, in order

Options:
      --terminal <TERMINAL>
          An extra terminal, by its number; the program's terminal when left out

  -h, --help
          Print help
```

## `kg thread paste`

```text
Paste text into the program, bracketed when the program asks for that

Usage: kg thread paste [OPTIONS] <ID> [TEXT]

Arguments:
  <ID>
          [env: KG_THREAD_ID=]

  [TEXT]
          The text. Omit it when `--file` is set

Options:
      --terminal <TERMINAL>
          An extra terminal, by its number; the program's terminal when left out

      --file <PATH>
          Read the paste from this path, or `-` for stdin

  -h, --help
          Print help
```

## `kg thread send`

```text
Type text into the program and press Enter

Usage: kg thread send [OPTIONS] <ID> [TEXT]

Arguments:
  <ID>
          [env: KG_THREAD_ID=]

  [TEXT]
          The text. Omit it when `--file` is set

Options:
      --file <PATH>
          Read the text from this path, or `-` for stdin

  -h, --help
          Print help
```

## `kg thread queue`

```text
Messages waiting for the agent's reply to end, in the order they send

Usage: kg thread queue <ID>

Arguments:
  <ID>
          [env: KG_THREAD_ID=]

Options:
  -h, --help
          Print help
```

## `kg thread unqueue`

```text
Remove a waiting message, so it is never sent

Usage: kg thread unqueue <ID> <MESSAGE>

Arguments:
  <ID>
          [env: KG_THREAD_ID=]

  <MESSAGE>
          The message to remove, by its number in `thread queue`

Options:
  -h, --help
          Print help
```

## `kg thread edit-queued`

```text
Change the text of a waiting message

Usage: kg thread edit-queued <ID> <MESSAGE> <TEXT>

Arguments:
  <ID>
          [env: KG_THREAD_ID=]

  <MESSAGE>
          The message to change, by its number in `thread queue`

  <TEXT>
          The text it sends instead

Options:
  -h, --help
          Print help
```

## `kg thread steer`

```text
Send text now: cancel the agent's reply and send it as the next message. Without it, a send while the reply runs waits its turn

Usage: kg thread steer [OPTIONS] <ID> [TEXT]

Arguments:
  <ID>
          [env: KG_THREAD_ID=]

  [TEXT]
          The text to send now

Options:
      --message <ID>
          The waiting message to send now, by its number in `thread queue`

  -h, --help
          Print help
```

## `kg thread edit-sent`

```text
Edit one of your sent chat messages and run it again from there. The replies after it leave the thread and the folder keeps every change they made. Offered only where the agent can fork before that message

Usage: kg thread edit-sent <ID> <SEQ> <TEXT>

Arguments:
  <ID>
          [env: KG_THREAD_ID=]

  <SEQ>
          The message's seq, as `thread events` lists it

  <TEXT>
          The text it sends instead; its files go again unchanged

Options:
  -h, --help
          Print help
```

## `kg thread continue`

```text
Continue the conversation in a new thread in the same folder: the agent's own fork of it, up to the end of the reply at `--after`, or all of it

Usage: kg thread continue [OPTIONS] <ID>

Arguments:
  <ID>
          [env: KG_THREAD_ID=]

Options:
      --after <AFTER>
          Any seq of the reply to continue after; the whole conversation when left out

      --title <TITLE>
          The new thread's title

  -h, --help
          Print help
```

## `kg thread terminal`

```text
Extra terminals: login shells in the thread's folder. To paste, type, or read an extra terminal (such as Terminal 1), pass `--terminal <N>` to `thread paste`, `thread input`, or `thread screen`

Usage: kg thread terminal <COMMAND>

Commands:
  new    Open another terminal in the thread's folder, running the login shell
  list   The thread's extra terminals
  close  Close an extra terminal and end its shell
  help   Print this message or the help of the given subcommand(s)

Options:
  -h, --help
          Print help
```

## `kg thread terminal new`

```text
Open another terminal in the thread's folder, running the login shell

Usage: kg thread terminal new <ID>

Arguments:
  <ID>
          [env: KG_THREAD_ID=]

Options:
  -h, --help
          Print help
```

## `kg thread terminal list`

```text
The thread's extra terminals

Usage: kg thread terminal list <ID>

Arguments:
  <ID>
          [env: KG_THREAD_ID=]

Options:
  -h, --help
          Print help
```

## `kg thread terminal close`

```text
Close an extra terminal and end its shell

Usage: kg thread terminal close <ID> <NUMBER>

Arguments:
  <ID>
          [env: KG_THREAD_ID=]

  <NUMBER>
          

Options:
  -h, --help
          Print help
```

## `kg thread turn`

```text
Record that an agent turn started or ended; an agent's own hook calls this

Usage: kg thread turn <COMMAND>

Commands:
  start  The person sent a prompt
  end    The agent finished its reply
  help   Print this message or the help of the given subcommand(s)

Options:
  -h, --help
          Print help
```

## `kg thread turn start`

```text
The person sent a prompt

Usage: kg thread turn start <ID>

Arguments:
  <ID>
          [env: KG_THREAD_ID=]

Options:
  -h, --help
          Print help
```

## `kg thread turn end`

```text
The agent finished its reply

Usage: kg thread turn end <ID>

Arguments:
  <ID>
          [env: KG_THREAD_ID=]

Options:
  -h, --help
          Print help
```

## `kg thread details`

```text
The thread's folder, program, branch, base branch and last commits, read from git without fetching

Usage: kg thread details <ID>

Arguments:
  <ID>
          [env: KG_THREAD_ID=]

Options:
  -h, --help
          Print help
```

## `kg thread links`

```text
http and https links printed in the thread's terminals: the program's, then each extra one. A link printed again moves to the end

Usage: kg thread links <ID>

Arguments:
  <ID>
          [env: KG_THREAD_ID=]

Options:
  -h, --help
          Print help
```

## `kg thread option`

```text
Choose one of the agent's modes or options, as the thread lists them

Usage: kg thread option <ID> <OPTION> <VALUE>

Arguments:
  <ID>
          [env: KG_THREAD_ID=]

  <OPTION>
          The option to set, such as `mode` or `model`

  <VALUE>
          One of the values the agent offers for it

Options:
  -h, --help
          Print help
```

## `kg thread archive`

```text
Archive a thread (`--self` for the thread that runs it; a named id equal to `KG_THREAD_ID` also needs `--self`)

Usage: kg thread archive [OPTIONS] <ID>

Arguments:
  <ID>
          The thread. Required unless `--self` is given
          
          [env: KG_THREAD_ID=]

Options:
      --self
          Act on the thread that runs this command, from KG_THREAD_ID

  -h, --help
          Print help
```

## `kg thread unarchive`

```text
Bring back an archived thread

Usage: kg thread unarchive <ID>

Arguments:
  <ID>
          [env: KG_THREAD_ID=]

Options:
  -h, --help
          Print help
```

## `kg thread delete`

```text
Delete a thread and its history for good (`--self` for the thread that runs it)

Usage: kg thread delete [OPTIONS] <ID>

Arguments:
  <ID>
          The thread. Required unless `--self` is given
          
          [env: KG_THREAD_ID=]

Options:
      --approval-thread-id <APPROVAL_THREAD_ID>
          The thread where a person approves this delete
          
          [env: KG_THREAD_ID=]

      --self
          Act on the thread that runs this command, from KG_THREAD_ID

  -h, --help
          Print help
```

## `kg thread delete-archived`

```text
Delete each archived thread and its history for good

Usage: kg thread delete-archived

Options:
  -h, --help
          Print help
```

## `kg thread delete-archived-many`

```text
Delete the archived threads it names, and their history for good

Usage: kg thread delete-archived-many [OPTIONS]

Options:
      --ids <THREAD_ID>
          The archived threads to delete, with the archived dependents of each

  -h, --help
          Print help
```

## `kg thread set-pinned`

```text
Pin or unpin a thread

Usage: kg thread set-pinned <ID> <PINNED>

Arguments:
  <ID>
          [env: KG_THREAD_ID=]

  <PINNED>
          [possible values: true, false]

Options:
  -h, --help
          Print help
```

## `kg thread notify`

```text
When this thread posts a system notification: default follows the global level, all, asks (only when it asks you), or muted

Usage: kg thread notify <ID> <LEVEL>

Arguments:
  <ID>
          [env: KG_THREAD_ID=]

  <LEVEL>
          [possible values: default, all, asks, muted]

Options:
  -h, --help
          Print help
```

## `kg thread rename`

```text
Rename a thread

Usage: kg thread rename <ID> <TITLE>

Arguments:
  <ID>
          [env: KG_THREAD_ID=]

  <TITLE>
          

Options:
  -h, --help
          Print help
```

## `kg thread move`

```text
Move a thread to another project; its history and children stay, and a thread out of Personal takes that project's folder

Usage: kg thread move [OPTIONS] --project-id <PROJECT_ID> <ID>

Arguments:
  <ID>
          [env: KG_THREAD_ID=]

Options:
      --project-id <PROJECT_ID>
          [env: KG_PROJECT_ID=]

      --self
          Act on the thread that runs this command, from KG_THREAD_ID

  -h, --help
          Print help
```

## `kg thread parent`

```text
Attach a thread under another thread, or detach it with `--clear`

Usage: kg thread parent [OPTIONS] <ID> [PARENT_THREAD_ID]

Arguments:
  <ID>
          [env: KG_THREAD_ID=]

  [PARENT_THREAD_ID]
          The parent thread to attach under

Options:
      --clear
          Detach the thread from its parent

  -h, --help
          Print help
```

## `kg thread mark-read`

```text
Mark a thread read

Usage: kg thread mark-read <ID>

Arguments:
  <ID>
          [env: KG_THREAD_ID=]

Options:
  -h, --help
          Print help
```

## `kg thread metadata`

```text
A plugin's metadata on a thread

Usage: kg thread metadata --plugin-id <PLUGIN_ID> <ID>

Arguments:
  <ID>
          [env: KG_THREAD_ID=]

Options:
      --plugin-id <PLUGIN_ID>
          

  -h, --help
          Print help
```

## `kg thread set-metadata`

```text
Set a plugin's metadata on a thread

Usage: kg thread set-metadata --plugin-id <PLUGIN_ID> --value <JSON> <ID>

Arguments:
  <ID>
          [env: KG_THREAD_ID=]

Options:
      --plugin-id <PLUGIN_ID>
          The plugin whose metadata this is

      --value <JSON>
          The metadata as JSON

  -h, --help
          Print help
```

## `kg thread events`

```text
A thread's events

Usage: kg thread events [OPTIONS] <ID>

Arguments:
  <ID>
          [env: KG_THREAD_ID=]

Options:
      --after-seq <AFTER_SEQ>
          Read only events after this seq

      --before-seq <BEFORE_SEQ>
          Read only events before this seq; with `--order desc`, the page above it

      --limit <LIMIT>
          How many events to read: 200 by default, 1000 at most

      --order <ORDER>
          [possible values: asc, desc]

      --kind <KIND>
          Only this event type, such as `message` or `turn.ended`

      --all
          Read the whole log instead of one page

  -h, --help
          Print help
```

## `kg thread wait-event`

```text
Wait for an event

Usage: kg thread wait-event [OPTIONS] --kind <KIND> --timeout-ms <TIMEOUT_MS> <ID>

Arguments:
  <ID>
          [env: KG_THREAD_ID=]

Options:
      --kind <KIND>
          

      --after-seq <AFTER_SEQ>
          

      --timeout-ms <TIMEOUT_MS>
          

  -h, --help
          Print help
```

## `kg thread wait`

```text
Wait until a reply ends, the program ends, or the time is up

Usage: kg thread wait --timeout-ms <TIMEOUT_MS> <ID>

Arguments:
  <ID>
          [env: KG_THREAD_ID=]

Options:
      --timeout-ms <TIMEOUT_MS>
          How long to wait, in milliseconds

  -h, --help
          Print help
```

## `kg thread ask`

```text
Ask the person a question and wait for their answer. The answer is the chosen option's text, or the text typed under Other; a cancelled question answers `cancel`

Usage: kg thread ask [OPTIONS] <ID> <TITLE>

Arguments:
  <ID>
          [env: KG_THREAD_ID=]

  <TITLE>
          

Options:
      --option <ID=LABEL>
          An option, as id=label. Repeat for at least two

      --describe <ID=TEXT>
          One line under an option, as id=text. Repeat for any option

      --other
          Offer an Other row that answers with the text the person types

  -h, --help
          Print help
```

## `kg thread start-again`

```text
Run a stopped or recovered thread's program again, in its folder. A resting thread does this when it is shown or sent text.

A claude thread, and a plain codex thread, resume their conversation; when kagan cannot find it, the agent starts a new one and the thread says so.

Usage: kg thread start-again <ID>

Arguments:
  <ID>
          [env: KG_THREAD_ID=]

Options:
  -h, --help
          Print help (see a summary with '-h')
```

## `kg thread wake`

```text
Usage: kg thread wake <THREAD_ID>

Arguments:
  <THREAD_ID>
          [env: KG_THREAD_ID=]

Options:
  -h, --help
          Print help
```

## `kg thread tools`

```text
Agent tools offered to the thread, with plugin instructions

Usage: kg thread tools <ID>

Arguments:
  <ID>
          [env: KG_THREAD_ID=]

Options:
  -h, --help
          Print help
```

## `kg thread files`

```text
The thread folder's files, as paths relative to it: tracked, and untracked unless ignored

Usage: kg thread files <ID>

Arguments:
  <ID>
          [env: KG_THREAD_ID=]

Options:
  -h, --help
          Print help
```

## `kg thread call-tool`

```text
Call an agent tool as the thread

Usage: kg thread call-tool [OPTIONS] <ID> <NAME>

Arguments:
  <ID>
          [env: KG_THREAD_ID=]

  <NAME>
          

Options:
      --input <INPUT>
          [default: {}]

  -h, --help
          Print help
```

## `kg thread interactions`

```text
Pending interactions waiting for an answer

Usage: kg thread interactions <ID>

Arguments:
  <ID>
          [env: KG_THREAD_ID=]

Options:
  -h, --help
          Print help
```

## `kg thread search`

```text
Threads whose title or kept terminal lines hold the text, ignoring case. Hidden threads are left out

Usage: kg thread search [OPTIONS] <TEXT>

Arguments:
  <TEXT>
          

Options:
      --limit <LIMIT>
          Most threads to return, from 1 to 200; 50 when left out

      --archived
          Also search archived threads. Each result says whether it is archived

  -h, --help
          Print help
```

## `kg automation`

```text
A named text, a program line, and a time, that starts a thread in a chosen folder

Usage: kg automation [OPTIONS] <COMMAND>

Commands:
  add     Save an automation on a project
  update  Change an automation. A field left out keeps its value
  run     Start a thread now. The next run does not move
  pause   Pause an automation. A thread it already started keeps running
  resume  Let a paused automation start threads again
  delete  Remove an automation. A thread it already started keeps running
  list    List automations, and the last ten threads their runs started
  open    Show the automations page, opening the window if it is closed, with a new automation for this project
  help    Print this message or the help of the given subcommand(s)

Options:
      --json
          Print compact JSON; failures print the error envelope

      --connect <TARGET>
          Send commands to a socket path or 127.0.0.1:<port>

      --host <ALIAS>
          Send commands to a paired host alias

      --safe-mode
          Start kagan with plugins paused and built-in views; grants and data are kept

  -h, --help
          Print help
```

## `kg automation add`

```text
Save an automation on a project

Usage: kg automation add [OPTIONS] --project-id <PROJECT_ID> --program <PROGRAM> <--every <EVERY>|--daily <DAILY>|--weekdays <WEEKDAYS>|--cron <CRON>|--in <IN_MINUTES>> <NAME> <BODY>

Arguments:
  <NAME>
          

  <BODY>
          The text to send once the program is running

Options:
      --project-id <PROJECT_ID>
          [env: KG_PROJECT_ID=]

      --program <PROGRAM>
          The program line, such as `claude` or `codex`

      --every <EVERY>
          Whole minutes between runs, from 1 to 1440

      --daily <DAILY>
          Every day at this local clock time, such as 09:00

      --weekdays <WEEKDAYS>
          Monday to Friday at this local clock time

      --cron <CRON>
          A five-field cron expression, in local time

      --in <IN_MINUTES>
          Run once, this many minutes from now, from 1 to 1440

      --environment <ENVIRONMENT>
          The folder each run starts in: project-default, personal, worktree[:<base>[:<branch>]], project-on:checkout:<branch>, or reuse:<environment-id>
          
          [default: project-default]

      --link <LINK>
          What runs the program: a terminal, or a chat program's own ACP connection

          Possible values:
          - terminal: A pty: the program draws its own screen
          - acp:      The agent protocol on the program's stdin and stdout; the center shows the transcript
          
          [default: terminal]

      --option <ID=VALUE>
          One of the agent's own options to set before its first message, as id=value such as `model=...`; repeat for each. Needs --link acp

  -h, --help
          Print help (see a summary with '-h')
```

## `kg automation update`

```text
Change an automation. A field left out keeps its value

Usage: kg automation update [OPTIONS] <ID>

Arguments:
  <ID>
          

Options:
      --name <NAME>
          The name it gets

      --text <TEXT>
          The text to send once the program is running

      --program <PROGRAM>
          The program line it runs

      --every <EVERY>
          Whole minutes between runs, from 1 to 1440

      --daily <DAILY>
          Every day at this local clock time, such as 09:00

      --weekdays <WEEKDAYS>
          Monday to Friday at this local clock time

      --cron <CRON>
          A five-field cron expression, in local time

      --in <IN_MINUTES>
          Run once, this many minutes from now, from 1 to 1440

      --environment <ENVIRONMENT>
          The folder each run starts in: project-default, personal, worktree[:<base>[:<branch>]], project-on:checkout:<branch>, or reuse:<environment-id>

      --link <LINK>
          What runs the program: a terminal, or a chat program's own ACP connection

          Possible values:
          - terminal: A pty: the program draws its own screen
          - acp:      The agent protocol on the program's stdin and stdout; the center shows the transcript

      --option <ID=VALUE>
          Replace the agent options with these, as id=value; repeat for each. No option clears them

  -h, --help
          Print help (see a summary with '-h')
```

## `kg automation run`

```text
Start a thread now. The next run does not move

Usage: kg automation run <ID>

Arguments:
  <ID>
          

Options:
  -h, --help
          Print help
```

## `kg automation pause`

```text
Pause an automation. A thread it already started keeps running

Usage: kg automation pause <ID>

Arguments:
  <ID>
          

Options:
  -h, --help
          Print help
```

## `kg automation resume`

```text
Let a paused automation start threads again

Usage: kg automation resume <ID>

Arguments:
  <ID>
          

Options:
  -h, --help
          Print help
```

## `kg automation delete`

```text
Remove an automation. A thread it already started keeps running

Usage: kg automation delete <ID>

Arguments:
  <ID>
          

Options:
  -h, --help
          Print help
```

## `kg automation list`

```text
List automations, and the last ten threads their runs started

Usage: kg automation list [OPTIONS]

Options:
      --project-id <PROJECT_ID>
          [env: KG_PROJECT_ID=]

  -h, --help
          Print help
```

## `kg automation open`

```text
Show the automations page, opening the window if it is closed, with a new automation for this project

Usage: kg automation open [OPTIONS]

Options:
      --project-id <PROJECT_ID>
          [env: KG_PROJECT_ID=]

  -h, --help
          Print help
```

## `kg project`

```text
Projects

Usage: kg project [OPTIONS] <COMMAND>

Commands:
  list         List projects
  get          Show a project
  add          Add a project for a folder
  remove       Remove a project and its threads
  set-program  Set the program a new thread in a project starts with; omit the program to clear it
  reorder      Move a project in the sidebar
  help         Print this message or the help of the given subcommand(s)

Options:
      --json
          Print compact JSON; failures print the error envelope

      --connect <TARGET>
          Send commands to a socket path or 127.0.0.1:<port>

      --host <ALIAS>
          Send commands to a paired host alias

      --safe-mode
          Start kagan with plugins paused and built-in views; grants and data are kept

  -h, --help
          Print help
```

## `kg project list`

```text
List projects

Usage: kg project list

Options:
  -h, --help
          Print help
```

## `kg project get`

```text
Show a project

Usage: kg project get <ID>

Arguments:
  <ID>
          [env: KG_PROJECT_ID=]

Options:
  -h, --help
          Print help
```

## `kg project add`

```text
Add a project for a folder

Usage: kg project add <PATH>

Arguments:
  <PATH>
          

Options:
  -h, --help
          Print help
```

## `kg project remove`

```text
Remove a project and its threads

Usage: kg project remove <ID>

Arguments:
  <ID>
          Project to remove

Options:
  -h, --help
          Print help
```

## `kg project set-program`

```text
Set the program a new thread in a project starts with; omit the program to clear it

Usage: kg project set-program <ID> [PROGRAM]

Arguments:
  <ID>
          

  [PROGRAM]
          The command line, as `kg program list` shows it

Options:
  -h, --help
          Print help
```

## `kg project reorder`

```text
Move a project in the sidebar

Usage: kg project reorder [OPTIONS] <ID>

Arguments:
  <ID>
          

Options:
      --before <BEFORE>
          Place before this project; omit to move to the end, still above Personal

  -h, --help
          Print help
```

## `kg program`

```text
Programs a new thread can run, as the new-thread picker lists them

Usage: kg program [OPTIONS] <COMMAND>

Commands:
  list    Programs found on the PATH, the shell, and the saved programs. The default is the project's program when it is installed, else the first installed known agent
  save    Save a program line under a name. A name already saved takes the new line, ACP flag, and icon, and keeps its pin
  rename  Give a saved program another name
  remove  Delete a saved program after the person approves it in kagan. The project and threads that used its line keep the line
  pin     Pin or unpin a saved program. Pinned ones are listed first among the saved programs
  help    Print this message or the help of the given subcommand(s)

Options:
      --json
          Print compact JSON; failures print the error envelope

      --connect <TARGET>
          Send commands to a socket path or 127.0.0.1:<port>

      --host <ALIAS>
          Send commands to a paired host alias

      --safe-mode
          Start kagan with plugins paused and built-in views; grants and data are kept

  -h, --help
          Print help
```

## `kg program list`

```text
Programs found on the PATH, the shell, and the saved programs. The default is the project's program when it is installed, else the first installed known agent

Usage: kg program list [OPTIONS]

Options:
      --project <PROJECT_ID>
          

  -h, --help
          Print help
```

## `kg program save`

```text
Save a program line under a name. A name already saved takes the new line, ACP flag, and icon, and keeps its pin

Usage: kg program save [OPTIONS] <NAME> <LINE>

Arguments:
  <NAME>
          

  <LINE>
          

Options:
      --acp
          Treat this saved program line as a direct ACP stdio command

      --icon <ICON>
          Local SVG icon file (at most 64 KiB)

  -h, --help
          Print help
```

## `kg program rename`

```text
Give a saved program another name

Usage: kg program rename <NAME> <TO>

Arguments:
  <NAME>
          

  <TO>
          

Options:
  -h, --help
          Print help
```

## `kg program remove`

```text
Delete a saved program after the person approves it in kagan. The project and threads that used its line keep the line

Usage: kg program remove <NAME>

Arguments:
  <NAME>
          

Options:
  -h, --help
          Print help
```

## `kg program pin`

```text
Pin or unpin a saved program. Pinned ones are listed first among the saved programs

Usage: kg program pin <NAME> <PINNED>

Arguments:
  <NAME>
          

  <PINNED>
          true to pin, false to unpin
          
          [possible values: true, false]

Options:
  -h, --help
          Print help
```

## `kg environment`

```text
Environments

Usage: kg environment [OPTIONS] <COMMAND>

Commands:
  get       Show an environment
  restore   Recreate a thread's environment
  branches  Local branches of a project
  setup     The setup script a worktree from this revision of a project would run
  set-base  Which branch change counts compare against
  remove    Remove a worktree again after git refused because of files it would keep
  help      Print this message or the help of the given subcommand(s)

Options:
      --json
          Print compact JSON; failures print the error envelope

      --connect <TARGET>
          Send commands to a socket path or 127.0.0.1:<port>

      --host <ALIAS>
          Send commands to a paired host alias

      --safe-mode
          Start kagan with plugins paused and built-in views; grants and data are kept

  -h, --help
          Print help
```

## `kg environment get`

```text
Show an environment

Usage: kg environment get <ID>

Arguments:
  <ID>
          [env: KG_ENVIRONMENT_ID=]

Options:
  -h, --help
          Print help
```

## `kg environment restore`

```text
Recreate a thread's environment

Usage: kg environment restore <THREAD_ID>

Arguments:
  <THREAD_ID>
          [env: KG_THREAD_ID=]

Options:
  -h, --help
          Print help
```

## `kg environment branches`

```text
Local branches of a project

Usage: kg environment branches <PROJECT_ID>

Arguments:
  <PROJECT_ID>
          [env: KG_PROJECT_ID=]

Options:
  -h, --help
          Print help
```

## `kg environment setup`

```text
The setup script a worktree from this revision of a project would run

Usage: kg environment setup <PROJECT_ID> <REV>

Arguments:
  <PROJECT_ID>
          [env: KG_PROJECT_ID=]

  <REV>
          

Options:
  -h, --help
          Print help
```

## `kg environment set-base`

```text
Which branch change counts compare against

Usage: kg environment set-base <ID> <BASE>

Arguments:
  <ID>
          [env: KG_ENVIRONMENT_ID=]

  <BASE>
          

Options:
  -h, --help
          Print help
```

## `kg environment remove`

```text
Remove a worktree again after git refused because of files it would keep

Usage: kg environment remove <ID>

Arguments:
  <ID>
          [env: KG_ENVIRONMENT_ID=]

Options:
  -h, --help
          Print help
```

## `kg env`

```text
Environment variables every program kagan starts gets, global or per project

Usage: kg env [OPTIONS] <COMMAND>

Commands:
  list    Names of the variables every program gets, or of a project's with --project. Values are never shown
  set     Set a variable. The value comes from stdin, or from a prompt that does not show it
  remove  Remove a variable
  help    Print this message or the help of the given subcommand(s)

Options:
      --json
          Print compact JSON; failures print the error envelope

      --connect <TARGET>
          Send commands to a socket path or 127.0.0.1:<port>

      --host <ALIAS>
          Send commands to a paired host alias

      --safe-mode
          Start kagan with plugins paused and built-in views; grants and data are kept

  -h, --help
          Print help
```

## `kg env list`

```text
Names of the variables every program gets, or of a project's with --project. Values are never shown

Usage: kg env list [OPTIONS]

Options:
      --project <PROJECT_ID>
          

  -h, --help
          Print help
```

## `kg env set`

```text
Set a variable. The value comes from stdin, or from a prompt that does not show it

Usage: kg env set [OPTIONS] <NAME>

Arguments:
  <NAME>
          

Options:
      --project <PROJECT_ID>
          

  -h, --help
          Print help
```

## `kg env remove`

```text
Remove a variable

Usage: kg env remove [OPTIONS] <NAME>

Arguments:
  <NAME>
          

Options:
      --project <PROJECT_ID>
          

  -h, --help
          Print help
```

## `kg plugin`

```text
Plugins

Usage: kg plugin [OPTIONS] <COMMAND>

Commands:
  cancel-install  Stop the plugin install that is running
  start           Open the ask for a new plugin
  command         Run one of a plugin's declared commands
  new             Scaffold a plugin
  check           Check a plugin without running it
  share           Check a committed, pushed plugin and print its index entry and install line
  reload          Reload installed code, asking a person about new powers
  dev             Watch an installed local plugin and reload on changes
  preview         Run a local plugin in a hidden kagan of its own, so this window stays free
  logs            Read plugin logs
  types           Write declarations for this version
  list            Installed plugins
  remove          Remove an installed plugin
  install         Install from `git:<url>@<ref>`, a local folder, or a plugin name an index lists
  update          Update to the latest commit: one plugin, or every git plugin with --all
  outdated        Git plugins whose pinned ref now names a newer commit
  index           The plugin indexes searched by name, in order
  search          Plugins the indexes list whose name or description holds the text
  enable          Enable a plugin
  disable         Disable a plugin
  rail            Hide a plugin's doors from the shelf, or show them again. The plugin keeps working
  config          Read or change a plugin setting
  use             Fill a slot with a plugin that offers it. `kagan` is the built-in
  help            Print this message or the help of the given subcommand(s)

Options:
      --json
          Print compact JSON; failures print the error envelope

      --connect <TARGET>
          Send commands to a socket path or 127.0.0.1:<port>

      --host <ALIAS>
          Send commands to a paired host alias

      --safe-mode
          Start kagan with plugins paused and built-in views; grants and data are kept

  -h, --help
          Print help
```

## `kg plugin cancel-install`

```text
Stop the plugin install that is running

Usage: kg plugin cancel-install

Options:
  -h, --help
          Print help
```

## `kg plugin start`

```text
Open the ask for a new plugin

Usage: kg plugin start

Options:
  -h, --help
          Print help
```

## `kg plugin command`

```text
Run one of a plugin's declared commands

Usage: kg plugin command [OPTIONS] <ID> <COMMAND>

Arguments:
  <ID>
          

  <COMMAND>
          

Options:
      --thread-id <THREAD_ID>
          [env: KG_THREAD_ID=]

      --project-id <PROJECT_ID>
          [env: KG_PROJECT_ID=]

  -h, --help
          Print help
```

## `kg plugin new`

```text
Scaffold a plugin

Usage: kg plugin new [OPTIONS] <NAME>

Arguments:
  <NAME>
          Plugin name; for example: kg plugin new hello

Options:
      --dir <DIR>
          

  -h, --help
          Print help
```

## `kg plugin check`

```text
Check a plugin without running it

Usage: kg plugin check [PATH]

Arguments:
  [PATH]
          [default: .]

Options:
  -h, --help
          Print help
```

## `kg plugin share`

```text
Check a committed, pushed plugin and print its index entry and install line

Usage: kg plugin share [PATH]

Arguments:
  [PATH]
          [default: .]

Options:
  -h, --help
          Print help
```

## `kg plugin reload`

```text
Reload installed code, asking a person about new powers

Usage: kg plugin reload [OPTIONS] <ID>

Arguments:
  <ID>
          

Options:
      --thread-id <THREAD_ID>
          [env: KG_THREAD_ID=]

  -h, --help
          Print help
```

## `kg plugin dev`

```text
Watch an installed local plugin and reload on changes

Usage: kg plugin dev [OPTIONS] [PATH]

Arguments:
  [PATH]
          [default: .]

Options:
      --thread-id <THREAD_ID>
          [env: KG_THREAD_ID=]

  -h, --help
          Print help
```

## `kg plugin preview`

```text
Run a local plugin in a hidden kagan of its own, so this window stays free

Usage: kg plugin preview <COMMAND>

Commands:
  start  Start a hidden kagan with a local plugin. The person approves it in their own window
  stop   Stop a preview and remove its folder
  list   Running previews
  help   Print this message or the help of the given subcommand(s)

Options:
  -h, --help
          Print help
```

## `kg plugin preview start`

```text
Start a hidden kagan with a local plugin. The person approves it in their own window

Usage: kg plugin preview start [OPTIONS] [PATH]

Arguments:
  [PATH]
          [default: .]

Options:
      --thread-id <THREAD_ID>
          The thread that asks. A second start for the same plugin on this thread replaces the first
          
          [env: KG_THREAD_ID=]

      --interactive-approvals
          Allow interactive approvals inside the preview window instead of failing with `NO_ONE_HERE`

  -h, --help
          Print help
```

## `kg plugin preview stop`

```text
Stop a preview and remove its folder

Usage: kg plugin preview stop <ID>

Arguments:
  <ID>
          

Options:
  -h, --help
          Print help
```

## `kg plugin preview list`

```text
Running previews

Usage: kg plugin preview list

Options:
  -h, --help
          Print help
```

## `kg plugin logs`

```text
Read plugin logs

Usage: kg plugin logs [OPTIONS] <ID>

Arguments:
  <ID>
          

Options:
      --follow
          

  -h, --help
          Print help
```

## `kg plugin types`

```text
Write declarations for this version

Usage: kg plugin types [PATH]

Arguments:
  [PATH]
          [default: .]

Options:
  -h, --help
          Print help
```

## `kg plugin list`

```text
Installed plugins

Usage: kg plugin list

Options:
  -h, --help
          Print help
```

## `kg plugin remove`

```text
Remove an installed plugin

Usage: kg plugin remove [OPTIONS] <ID>

Arguments:
  <ID>
          

Options:
      --thread-id <THREAD_ID>
          The thread where a person approves this removal
          
          [env: KG_THREAD_ID=]

  -h, --help
          Print help
```

## `kg plugin install`

```text
Install from `git:<url>@<ref>`, a local folder, or a plugin name an index lists

Usage: kg plugin install [OPTIONS] <SOURCE>

Arguments:
  <SOURCE>
          

Options:
      --plugin <PLUGIN>
          

      --thread-id <THREAD_ID>
          The thread where a person approves the plugin's powers
          
          [env: KG_THREAD_ID=]

  -h, --help
          Print help
```

## `kg plugin update`

```text
Update to the latest commit: one plugin, or every git plugin with --all

Usage: kg plugin update [OPTIONS] [ID]

Arguments:
  [ID]
          The plugin to update

Options:
      --all
          Update every git plugin that has a newer commit

      --thread-id <THREAD_ID>
          The thread where a person approves new powers
          
          [env: KG_THREAD_ID=]

  -h, --help
          Print help
```

## `kg plugin outdated`

```text
Git plugins whose pinned ref now names a newer commit

Usage: kg plugin outdated

Options:
  -h, --help
          Print help
```

## `kg plugin index`

```text
The plugin indexes searched by name, in order

Usage: kg plugin index <COMMAND>

Commands:
  add     Add an index: `git:<url>@<ref>`, or a file or folder on this computer
  list    The indexes, first searched first
  remove  Remove an index
  help    Print this message or the help of the given subcommand(s)

Options:
  -h, --help
          Print help
```

## `kg plugin index add`

```text
Add an index: `git:<url>@<ref>`, or a file or folder on this computer

Usage: kg plugin index add <LOCATION>

Arguments:
  <LOCATION>
          

Options:
  -h, --help
          Print help
```

## `kg plugin index list`

```text
The indexes, first searched first

Usage: kg plugin index list

Options:
  -h, --help
          Print help
```

## `kg plugin index remove`

```text
Remove an index

Usage: kg plugin index remove <LOCATION>

Arguments:
  <LOCATION>
          

Options:
  -h, --help
          Print help
```

## `kg plugin search`

```text
Plugins the indexes list whose name or description holds the text

Usage: kg plugin search [TEXT]

Arguments:
  [TEXT]
          [default: ""]

Options:
  -h, --help
          Print help
```

## `kg plugin enable`

```text
Enable a plugin

Usage: kg plugin enable <ID>

Arguments:
  <ID>
          

Options:
  -h, --help
          Print help
```

## `kg plugin disable`

```text
Disable a plugin

Usage: kg plugin disable <ID>

Arguments:
  <ID>
          

Options:
  -h, --help
          Print help
```

## `kg plugin rail`

```text
Hide a plugin's doors from the shelf, or show them again. The plugin keeps working

Usage: kg plugin rail <ID> <ACTION>

Arguments:
  <ID>
          The plugin id, then hide or show

  <ACTION>
          [possible values: hide, show]

Options:
  -h, --help
          Print help
```

## `kg plugin config`

```text
Read or change a plugin setting

Usage: kg plugin config [OPTIONS] <ID> <COMMAND>

Commands:
  get    Read a setting
  set    Change a setting
  clear  Forget a secret, or clear a project setting
  help   Print this message or the help of the given subcommand(s)

Arguments:
  <ID>
          

Options:
      --thread-id <THREAD_ID>
          The thread where a person approves a folder setting
          
          [env: KG_THREAD_ID=]

  -h, --help
          Print help
```

## `kg plugin config get`

```text
Read a setting

Usage: kg plugin config get <KEY>

Arguments:
  <KEY>
          

Options:
  -h, --help
          Print help
```

## `kg plugin config set`

```text
Change a setting

Usage: kg plugin config set <KEY> [VALUE]

Arguments:
  <KEY>
          

  [VALUE]
          Omit it to type it at a prompt that does not show it, or to pipe it on stdin. Do that for a secret, so it stays out of your shell history

Options:
  -h, --help
          Print help
```

## `kg plugin config clear`

```text
Forget a secret, or clear a project setting

Usage: kg plugin config clear <KEY>

Arguments:
  <KEY>
          

Options:
  -h, --help
          Print help
```

## `kg plugin use`

```text
Fill a slot with a plugin that offers it. `kagan` is the built-in

Usage: kg plugin use [OPTIONS] <SLOT> <ID>

Arguments:
  <SLOT>
          [possible values: threads, review, chat]

  <ID>
          A plugin id, or `kagan`

Options:
      --thread-id <THREAD_ID>
          The thread where a person approves the choice
          
          [env: KG_THREAD_ID=]

  -h, --help
          Print help
```

## `kg sidebar`

```text
Projects, sections and threads as the sidebar shows them

Usage: kg sidebar [OPTIONS]

Options:
      --json
          Print compact JSON; failures print the error envelope

      --connect <TARGET>
          Send commands to a socket path or 127.0.0.1:<port>

      --host <ALIAS>
          Send commands to a paired host alias

      --safe-mode
          Start kagan with plugins paused and built-in views; grants and data are kept

  -h, --help
          Print help
```

## `kg section`

```text
Named groups threads are filed under

Usage: kg section [OPTIONS] <COMMAND>

Commands:
  create  Create a section, and file a thread under it
  rename  Rename a section
  delete  Remove a section. Threads in it stay, unfiled
  file    File a thread under a section. Omit the section to clear it
  help    Print this message or the help of the given subcommand(s)

Options:
      --json
          Print compact JSON; failures print the error envelope

      --connect <TARGET>
          Send commands to a socket path or 127.0.0.1:<port>

      --host <ALIAS>
          Send commands to a paired host alias

      --safe-mode
          Start kagan with plugins paused and built-in views; grants and data are kept

  -h, --help
          Print help
```

## `kg section create`

```text
Create a section, and file a thread under it

Usage: kg section create [OPTIONS] <NAME>

Arguments:
  <NAME>
          

Options:
      --thread-id <THREAD_ID>
          [env: KG_THREAD_ID=]

  -h, --help
          Print help
```

## `kg section rename`

```text
Rename a section

Usage: kg section rename <ID> <NAME>

Arguments:
  <ID>
          

  <NAME>
          

Options:
  -h, --help
          Print help
```

## `kg section delete`

```text
Remove a section. Threads in it stay, unfiled

Usage: kg section delete <ID>

Arguments:
  <ID>
          

Options:
  -h, --help
          Print help
```

## `kg section file`

```text
File a thread under a section. Omit the section to clear it

Usage: kg section file [OPTIONS] --thread-id <THREAD_ID>

Options:
      --thread-id <THREAD_ID>
          [env: KG_THREAD_ID=]

      --section-id <SECTION_ID>
          

  -h, --help
          Print help
```

## `kg saved-prompt`

```text
Saved prompts: stored text the person can send

Usage: kg saved-prompt [OPTIONS] <COMMAND>

Commands:
  add     Save text the person can send later. Give the text, or --file (`-` for stdin)
  edit    Change a saved prompt's title and text. Its star stays
  search  Saved prompts whose title or body contains this text. An empty search lists them all
  star    Star or unstar a saved prompt
  delete  Delete a saved prompt after the person approves it in kagan
  send    Send a saved prompt to a thread
  help    Print this message or the help of the given subcommand(s)

Options:
      --json
          Print compact JSON; failures print the error envelope

      --connect <TARGET>
          Send commands to a socket path or 127.0.0.1:<port>

      --host <ALIAS>
          Send commands to a paired host alias

      --safe-mode
          Start kagan with plugins paused and built-in views; grants and data are kept

  -h, --help
          Print help
```

## `kg saved-prompt add`

```text
Save text the person can send later. Give the text, or --file (`-` for stdin)

Usage: kg saved-prompt add [OPTIONS] <TITLE> [BODY]

Arguments:
  <TITLE>
          

  [BODY]
          The text to save. Omit it when `--file` is set

Options:
      --file <PATH>
          Read the text from this path, or `-` for stdin

  -h, --help
          Print help
```

## `kg saved-prompt edit`

```text
Change a saved prompt's title and text. Its star stays

Usage: kg saved-prompt edit <ID> <TITLE> <BODY>

Arguments:
  <ID>
          

  <TITLE>
          

  <BODY>
          

Options:
  -h, --help
          Print help
```

## `kg saved-prompt search`

```text
Saved prompts whose title or body contains this text. An empty search lists them all

Usage: kg saved-prompt search [TEXT]

Arguments:
  [TEXT]
          [default: ""]

Options:
  -h, --help
          Print help
```

## `kg saved-prompt star`

```text
Star or unstar a saved prompt

Usage: kg saved-prompt star <ID> <STARRED>

Arguments:
  <ID>
          

  <STARRED>
          [possible values: true, false]

Options:
  -h, --help
          Print help
```

## `kg saved-prompt delete`

```text
Delete a saved prompt after the person approves it in kagan

Usage: kg saved-prompt delete <ID>

Arguments:
  <ID>
          

Options:
  -h, --help
          Print help
```

## `kg saved-prompt send`

```text
Send a saved prompt to a thread

Usage: kg saved-prompt send <ID> <THREAD_ID>

Arguments:
  <ID>
          

  <THREAD_ID>
          [env: KG_THREAD_ID=]

Options:
  -h, --help
          Print help
```

## `kg theme`

```text
Read or change appearance

Usage: kg theme [OPTIONS] <COMMAND>

Commands:
  get     Selected theme and mode
  set     Select a theme and mode
  new     Copy a theme to `<dataDir>/themes/<id>.json` and print its path
  folder  Print the folder of your own theme files, making it when missing
  help    Print this message or the help of the given subcommand(s)

Options:
      --json
          Print compact JSON; failures print the error envelope

      --connect <TARGET>
          Send commands to a socket path or 127.0.0.1:<port>

      --host <ALIAS>
          Send commands to a paired host alias

      --safe-mode
          Start kagan with plugins paused and built-in views; grants and data are kept

  -h, --help
          Print help
```

## `kg theme get`

```text
Selected theme and mode

Usage: kg theme get

Options:
  -h, --help
          Print help
```

## `kg theme set`

```text
Select a theme and mode

Usage: kg theme set <THEME> <MODE>

Arguments:
  <THEME>
          

  <MODE>
          Possible values:
          - light
          - dark
          - system: Follow the operating system's light or dark mode

Options:
  -h, --help
          Print help (see a summary with '-h')
```

## `kg theme new`

```text
Copy a theme to `<dataDir>/themes/<id>.json` and print its path

Usage: kg theme new [OPTIONS] <ID>

Arguments:
  <ID>
          The new file's id: lowercase letters, digits and dashes

Options:
      --from <FROM>
          The theme to copy; the one in use when left out

  -h, --help
          Print help
```

## `kg theme folder`

```text
Print the folder of your own theme files, making it when missing

Usage: kg theme folder

Options:
  -h, --help
          Print help
```

## `kg settings`

```text
The settings page in the window

Usage: kg settings [OPTIONS] <COMMAND>

Commands:
  open     Show the settings page, opening the window if it is closed
  plugins  Show the plugin management section
  project  Show a project's page: its environment variables, default program, and agent rules
  help     Print this message or the help of the given subcommand(s)

Options:
      --json
          Print compact JSON; failures print the error envelope

      --connect <TARGET>
          Send commands to a socket path or 127.0.0.1:<port>

      --host <ALIAS>
          Send commands to a paired host alias

      --safe-mode
          Start kagan with plugins paused and built-in views; grants and data are kept

  -h, --help
          Print help
```

## `kg settings open`

```text
Show the settings page, opening the window if it is closed

Usage: kg settings open

Options:
  -h, --help
          Print help
```

## `kg settings plugins`

```text
Show the plugin management section

Usage: kg settings plugins

Options:
  -h, --help
          Print help
```

## `kg settings project`

```text
Show a project's page: its environment variables, default program, and agent rules

Usage: kg settings project <ID>

Arguments:
  <ID>
          

Options:
  -h, --help
          Print help
```

## `kg window`

```text
The application menu and the window

Usage: kg window [OPTIONS] <COMMAND>

Commands:
  about                        Show the application name and version
  hide                         Hide kagan
  hide-others                  Hide the other applications
  show-all                     Show the applications hidden by Hide Others
  quit                         Quit. Programs still running end
  minimize                     Minimize the window
  zoom                         Zoom the window
  close                        Close the window. Programs keep running
  next-thread                  Open the next visible thread and focus its terminal
  previous-thread              Open the previous visible thread and focus its terminal
  thread                       Open the Nth visible thread and focus its terminal
  next-thread-needing-you      Open the next thread needing you and focus its terminal
  previous-thread-needing-you  Open the previous thread needing you and focus its terminal
  focus-terminal               Focus the shown thread's terminal
  toggle-review-wrap           Toggle wrapping in the open diff review
  toggle-review-split          Toggle side by side in the open diff review
  toggle-activity-log          Show or hide the activity log above the list's foot
  command-list                 Open the command list
  shortcut-sheet               Show every shortcut with its key, read-only
  search-threads               Open the command list on thread search
  saved-prompts                Open the command list on saved prompts
  next-terminal                Move the keyboard to the shown thread's next terminal
  previous-terminal            Move the keyboard to the shown thread's previous terminal
  open-local-link              Open the newest local link the shown thread printed, such as `localhost:3000`, in the system browser
  focus-next-section           Move the keyboard to the next section: the sidebar, the center, then the right panels
  focus-previous-section       Move the keyboard to the previous section
  help                         Print this message or the help of the given subcommand(s)

Options:
      --json
          Print compact JSON; failures print the error envelope

      --connect <TARGET>
          Send commands to a socket path or 127.0.0.1:<port>

      --host <ALIAS>
          Send commands to a paired host alias

      --safe-mode
          Start kagan with plugins paused and built-in views; grants and data are kept

  -h, --help
          Print help
```

## `kg window about`

```text
Show the application name and version

Usage: kg window about

Options:
  -h, --help
          Print help
```

## `kg window hide`

```text
Hide kagan

Usage: kg window hide

Options:
  -h, --help
          Print help
```

## `kg window hide-others`

```text
Hide the other applications

Usage: kg window hide-others

Options:
  -h, --help
          Print help
```

## `kg window show-all`

```text
Show the applications hidden by Hide Others

Usage: kg window show-all

Options:
  -h, --help
          Print help
```

## `kg window quit`

```text
Quit. Programs still running end

Usage: kg window quit

Options:
  -h, --help
          Print help
```

## `kg window minimize`

```text
Minimize the window

Usage: kg window minimize

Options:
  -h, --help
          Print help
```

## `kg window zoom`

```text
Zoom the window

Usage: kg window zoom

Options:
  -h, --help
          Print help
```

## `kg window close`

```text
Close the window. Programs keep running

Usage: kg window close

Options:
  -h, --help
          Print help
```

## `kg window next-thread`

```text
Open the next visible thread and focus its terminal

Usage: kg window next-thread

Options:
  -h, --help
          Print help
```

## `kg window previous-thread`

```text
Open the previous visible thread and focus its terminal

Usage: kg window previous-thread

Options:
  -h, --help
          Print help
```

## `kg window thread`

```text
Open the Nth visible thread and focus its terminal

Usage: kg window thread <INDEX>

Arguments:
  <INDEX>
          

Options:
  -h, --help
          Print help
```

## `kg window next-thread-needing-you`

```text
Open the next thread needing you and focus its terminal

Usage: kg window next-thread-needing-you

Options:
  -h, --help
          Print help
```

## `kg window previous-thread-needing-you`

```text
Open the previous thread needing you and focus its terminal

Usage: kg window previous-thread-needing-you

Options:
  -h, --help
          Print help
```

## `kg window focus-terminal`

```text
Focus the shown thread's terminal

Usage: kg window focus-terminal

Options:
  -h, --help
          Print help
```

## `kg window toggle-review-wrap`

```text
Toggle wrapping in the open diff review

Usage: kg window toggle-review-wrap

Options:
  -h, --help
          Print help
```

## `kg window toggle-review-split`

```text
Toggle side by side in the open diff review

Usage: kg window toggle-review-split

Options:
  -h, --help
          Print help
```

## `kg window toggle-activity-log`

```text
Show or hide the activity log above the list's foot

Usage: kg window toggle-activity-log

Options:
  -h, --help
          Print help
```

## `kg window command-list`

```text
Open the command list

Usage: kg window command-list

Options:
  -h, --help
          Print help
```

## `kg window shortcut-sheet`

```text
Show every shortcut with its key, read-only

Usage: kg window shortcut-sheet

Options:
  -h, --help
          Print help
```

## `kg window search-threads`

```text
Open the command list on thread search

Usage: kg window search-threads

Options:
  -h, --help
          Print help
```

## `kg window saved-prompts`

```text
Open the command list on saved prompts

Usage: kg window saved-prompts

Options:
  -h, --help
          Print help
```

## `kg window next-terminal`

```text
Move the keyboard to the shown thread's next terminal

Usage: kg window next-terminal

Options:
  -h, --help
          Print help
```

## `kg window previous-terminal`

```text
Move the keyboard to the shown thread's previous terminal

Usage: kg window previous-terminal

Options:
  -h, --help
          Print help
```

## `kg window open-local-link`

```text
Open the newest local link the shown thread printed, such as `localhost:3000`, in the system browser

Usage: kg window open-local-link

Options:
  -h, --help
          Print help
```

## `kg window focus-next-section`

```text
Move the keyboard to the next section: the sidebar, the center, then the right panels

Usage: kg window focus-next-section

Options:
  -h, --help
          Print help
```

## `kg window focus-previous-section`

```text
Move the keyboard to the previous section

Usage: kg window focus-previous-section

Options:
  -h, --help
          Print help
```

## `kg surface`

```text
Plugin surfaces in the window

Usage: kg surface [OPTIONS] <COMMAND>

Commands:
  list      Declared plugin surfaces, and which are on screen
  threads   Show the threads list in the left sidebar
  open      Show a declared surface. Succeeds only when it is on screen
  close     Close a left tool, a center page, or a right tab
  snapshot  Controls and text on a web panel's page, each control with a ref for the next command
  click     Click the control with this ref
  fill      Set a control's text
  type      Insert text into the focused control
  press     Press enter, escape, tab, a letter, or an arrow
  select    Choose a <select> option by value or label
  scroll    Scroll the page by dy pixels
  help      Print this message or the help of the given subcommand(s)

Options:
      --json
          Print compact JSON; failures print the error envelope

      --connect <TARGET>
          Send commands to a socket path or 127.0.0.1:<port>

      --host <ALIAS>
          Send commands to a paired host alias

      --safe-mode
          Start kagan with plugins paused and built-in views; grants and data are kept

  -h, --help
          Print help
```

## `kg surface list`

```text
Declared plugin surfaces, and which are on screen

Usage: kg surface list

Options:
  -h, --help
          Print help
```

## `kg surface threads`

```text
Show the threads list in the left sidebar

Usage: kg surface threads

Options:
  -h, --help
          Print help
```

## `kg surface open`

```text
Show a declared surface. Succeeds only when it is on screen

Usage: kg surface open <PLUGIN> <ID>

Arguments:
  <PLUGIN>
          

  <ID>
          

Options:
  -h, --help
          Print help
```

## `kg surface close`

```text
Close a left tool, a center page, or a right tab

Usage: kg surface close <PLUGIN> <ID>

Arguments:
  <PLUGIN>
          

  <ID>
          

Options:
  -h, --help
          Print help
```

## `kg surface snapshot`

```text
Controls and text on a web panel's page, each control with a ref for the next command

Usage: kg surface snapshot <PLUGIN> <ID>

Arguments:
  <PLUGIN>
          

  <ID>
          

Options:
  -h, --help
          Print help
```

## `kg surface click`

```text
Click the control with this ref

Usage: kg surface click <PLUGIN> <ID> <ref>

Arguments:
  <PLUGIN>
          

  <ID>
          

  <ref>
          

Options:
  -h, --help
          Print help
```

## `kg surface fill`

```text
Set a control's text

Usage: kg surface fill <PLUGIN> <ID> <ref> <TEXT>

Arguments:
  <PLUGIN>
          

  <ID>
          

  <ref>
          

  <TEXT>
          

Options:
  -h, --help
          Print help
```

## `kg surface type`

```text
Insert text into the focused control

Usage: kg surface type <PLUGIN> <ID> <TEXT>

Arguments:
  <PLUGIN>
          

  <ID>
          

  <TEXT>
          

Options:
  -h, --help
          Print help
```

## `kg surface press`

```text
Press enter, escape, tab, a letter, or an arrow

Usage: kg surface press <PLUGIN> <ID> <KEY>

Arguments:
  <PLUGIN>
          

  <ID>
          

  <KEY>
          

Options:
  -h, --help
          Print help
```

## `kg surface select`

```text
Choose a <select> option by value or label

Usage: kg surface select <PLUGIN> <ID> <ref> <OPTION>

Arguments:
  <PLUGIN>
          

  <ID>
          

  <ref>
          

  <OPTION>
          

Options:
  -h, --help
          Print help
```

## `kg surface scroll`

```text
Scroll the page by dy pixels

Usage: kg surface scroll <PLUGIN> <ID> <DY>

Arguments:
  <PLUGIN>
          

  <ID>
          

  <DY>
          

Options:
  -h, --help
          Print help
```

## `kg keymap`

```text
Keyboard shortcuts: built-in ones and plugin commands

Usage: kg keymap [OPTIONS] <COMMAND>

Commands:
  get     Saved shortcut overrides in each context, and the key of each enabled plugin's commands
  export  Write the keymap file to this path, or print it
  import  Replace every saved shortcut from a keymap file, after showing what changes
  check   Report every pair of built-in and fixed shortcuts whose keys overlap, and exit non-zero when one does
  set     Rebind a shortcut, or reset it
  remove  Leave a shortcut with no key, until it is set or reset
  reset   Drop every saved shortcut, or one context's
  help    Print this message or the help of the given subcommand(s)

Options:
      --json
          Print compact JSON; failures print the error envelope

      --connect <TARGET>
          Send commands to a socket path or 127.0.0.1:<port>

      --host <ALIAS>
          Send commands to a paired host alias

      --safe-mode
          Start kagan with plugins paused and built-in views; grants and data are kept

  -h, --help
          Print help
```

## `kg keymap get`

```text
Saved shortcut overrides in each context, and the key of each enabled plugin's commands

Usage: kg keymap get

Options:
  -h, --help
          Print help
```

## `kg keymap export`

```text
Write the keymap file to this path, or print it

Usage: kg keymap export [PATH]

Arguments:
  [PATH]
          File to write; omit to print the keymap

Options:
  -h, --help
          Print help
```

## `kg keymap import`

```text
Replace every saved shortcut from a keymap file, after showing what changes

Usage: kg keymap import [OPTIONS] [FILE]

Arguments:
  [FILE]
          File to read, or `-` for stdin

Options:
      --force
          Save even when the file takes a key another shortcut holds

  -h, --help
          Print help
```

## `kg keymap check`

```text
Report every pair of built-in and fixed shortcuts whose keys overlap, and exit non-zero when one does

Usage: kg keymap check [OPTIONS]

Options:
      --platform <PLATFORM>
          Machine whose keys to check; defaults to this one
          
          [possible values: mac, windows, linux]

  -h, --help
          Print help
```

## `kg keymap set`

```text
Rebind a shortcut, or reset it

Usage: kg keymap set [OPTIONS] <ACTION> [KEY]

Arguments:
  <ACTION>
          Action name, such as `ToggleSidebar`, or `<plugin-id>:<command>` for a plugin's command

  [KEY]
          Chord to record. Empty with `--reset`

Options:
      --reset
          Drop the saved chord and use the default key

      --replace
          Give the key to this action even when another shortcut holds it

  -h, --help
          Print help
```

## `kg keymap remove`

```text
Leave a shortcut with no key, until it is set or reset

Usage: kg keymap remove <ACTION>

Arguments:
  <ACTION>
          `<plugin-id>:<command>`

Options:
  -h, --help
          Print help
```

## `kg keymap reset`

```text
Drop every saved shortcut, or one context's

Usage: kg keymap reset [CONTEXT]

Arguments:
  [CONTEXT]
          Context to clear, such as `review`; omit for every context

          Possible values:
          - window
          - terminal:      Reserved: the terminal program owns these keys
          - review
          - review-tree
          - chat
          - sidebar
          - settings
          - picker
          - start
          - pages
          - saved-prompts

Options:
  -h, --help
          Print help (see a summary with '-h')
```

## `kg preference`

```text
Read or save a preference: confirm-archive, agent-integration, allow-native-subagents, default-acp-mode, notify, plugin-status, plugin-safe-mode, update-check, usage-limits, branch-prefix, font-ui, font-terminal, terminal-copy-on-select, terminal-links-browser, chat-links-browser, density, setup-guide, sidebar-order, sidebar-hide-empty-projects, sidebar-unread-first, sidebar-compact-rows, drawer-default-open, activity-strip-visible, delete-archived, delete-archived-days, terminal-font-size, review-viewed, rail-hidden, slot.threads, slot.review and slot.chat (set from the window or with kg plugin use), or one window's `<window>.left-sidebar`, `<window>.left-width`, `<window>.right-width`, `<window>.review-wrap` and `<window>.review-split`, where `<window>` is a window id such as main

Usage: kg preference [OPTIONS] <COMMAND>

Commands:
  get   Read a preference
  set   Save a preference
  help  Print this message or the help of the given subcommand(s)

Options:
      --json
          Print compact JSON; failures print the error envelope

      --connect <TARGET>
          Send commands to a socket path or 127.0.0.1:<port>

      --host <ALIAS>
          Send commands to a paired host alias

      --safe-mode
          Start kagan with plugins paused and built-in views; grants and data are kept

  -h, --help
          Print help
```

## `kg preference get`

```text
Read a preference

Usage: kg preference get <KEY>

Arguments:
  <KEY>
          

Options:
  -h, --help
          Print help
```

## `kg preference set`

```text
Save a preference

Usage: kg preference set <KEY> <VALUE>

Arguments:
  <KEY>
          

  <VALUE>
          

Options:
  -h, --help
          Print help
```

## `kg instructions`

```text
Agent rules: the global rules, or one project's, that a thread's program is told

Usage: kg instructions [OPTIONS] <COMMAND>

Commands:
  get    Show the agent rules: global, or one project's with --project
  set    Replace the agent rules. Give the text, or --file (`-` for stdin)
  clear  Remove the agent rules
  help   Print this message or the help of the given subcommand(s)

Options:
      --json
          Print compact JSON; failures print the error envelope

      --connect <TARGET>
          Send commands to a socket path or 127.0.0.1:<port>

      --host <ALIAS>
          Send commands to a paired host alias

      --safe-mode
          Start kagan with plugins paused and built-in views; grants and data are kept

  -h, --help
          Print help
```

## `kg instructions get`

```text
Show the agent rules: global, or one project's with --project

Usage: kg instructions get [OPTIONS]

Options:
      --project <PROJECT>
          Project whose rules to show

  -h, --help
          Print help
```

## `kg instructions set`

```text
Replace the agent rules. Give the text, or --file (`-` for stdin)

Usage: kg instructions set [OPTIONS] [TEXT]

Arguments:
  [TEXT]
          The rules text. Omit it when `--file` is set

Options:
      --file <PATH>
          Read the rules from this path, or `-` for stdin

      --project <PROJECT>
          Project whose rules to replace

  -h, --help
          Print help
```

## `kg instructions clear`

```text
Remove the agent rules

Usage: kg instructions clear [OPTIONS]

Options:
      --project <PROJECT>
          Project whose rules to remove

  -h, --help
          Print help
```

## `kg ui`

```text
Native window for QA and agents

Usage: kg ui [OPTIONS] <COMMAND>

Commands:
  snapshot    Observed elements with stable ids, roles, bounds, and focus state
  click       Click the center of an element. `--within` picks the one inside that element, when several match
  fill        Set a web page control's text
  type        Send text to the focused control
  press       Press enter, escape, tab, a letter, or an arrow in the web page the ref names
  select      Choose a web page select control's option
  key         Send one or more keystrokes separated by spaces, such as escape, cmd-, or "f7 f8"; keys never outlive the command
  attach      Attach a file to the shown chat's prompt, as a drop would
  scroll      Scroll an element by dy pixels: a negative dy scrolls down, a positive dy scrolls up
  drag        Press an element, drag it onto another, and release. `--at` picks the target's top quarter, middle or bottom quarter. `--hold` keeps the button down: finish with `kg ui drop`, or cancel with `kg ui key escape`
  drop        Release a drag that `kg ui drag --hold` left held, where the pointer is
  screenshot  Save a PNG without focusing the window
  resize      Resize an offscreen window, so a narrow state can be captured
  design      Open the design gallery page in kagan's main window
  help        Print this message or the help of the given subcommand(s)

Options:
      --json
          Print compact JSON; failures print the error envelope

      --connect <TARGET>
          Send commands to a socket path or 127.0.0.1:<port>

      --host <ALIAS>
          Send commands to a paired host alias

      --safe-mode
          Start kagan with plugins paused and built-in views; grants and data are kept

  -h, --help
          Print help
```

## `kg ui snapshot`

```text
Observed elements with stable ids, roles, bounds, and focus state

Usage: kg ui snapshot [OPTIONS]

Options:
      --window <WINDOW>
          [default: 0]

  -h, --help
          Print help
```

## `kg ui click`

```text
Click the center of an element. `--within` picks the one inside that element, when several match

Usage: kg ui click [OPTIONS] <ELEMENT_ID>

Arguments:
  <ELEMENT_ID>
          

Options:
      --within <WITHIN>
          

      --window <WINDOW>
          [default: 0]

  -h, --help
          Print help
```

## `kg ui fill`

```text
Set a web page control's text

Usage: kg ui fill [OPTIONS] <ELEMENT_ID> <TEXT>

Arguments:
  <ELEMENT_ID>
          

  <TEXT>
          

Options:
      --window <WINDOW>
          [default: 0]

  -h, --help
          Print help
```

## `kg ui type`

```text
Send text to the focused control

Usage: kg ui type [OPTIONS] <TEXT>

Arguments:
  <TEXT>
          

Options:
      --window <WINDOW>
          [default: 0]

  -h, --help
          Print help
```

## `kg ui press`

```text
Press enter, escape, tab, a letter, or an arrow in the web page the ref names

Usage: kg ui press [OPTIONS] <ELEMENT_ID> <KEY>

Arguments:
  <ELEMENT_ID>
          

  <KEY>
          

Options:
      --window <WINDOW>
          [default: 0]

  -h, --help
          Print help
```

## `kg ui select`

```text
Choose a web page select control's option

Usage: kg ui select [OPTIONS] <ELEMENT_ID> <OPTION>

Arguments:
  <ELEMENT_ID>
          

  <OPTION>
          

Options:
      --window <WINDOW>
          [default: 0]

  -h, --help
          Print help
```

## `kg ui key`

```text
Send one or more keystrokes separated by spaces, such as escape, cmd-, or "f7 f8"; keys never outlive the command

Usage: kg ui key [OPTIONS] <KEYSTROKE>

Arguments:
  <KEYSTROKE>
          

Options:
      --window <WINDOW>
          [default: 0]

  -h, --help
          Print help
```

## `kg ui attach`

```text
Attach a file to the shown chat's prompt, as a drop would

Usage: kg ui attach [OPTIONS] <PATH>

Arguments:
  <PATH>
          The file to attach

Options:
      --window <WINDOW>
          [default: 0]

  -h, --help
          Print help
```

## `kg ui scroll`

```text
Scroll an element by dy pixels: a negative dy scrolls down, a positive dy scrolls up

Usage: kg ui scroll [OPTIONS] <ELEMENT_ID> <DY>

Arguments:
  <ELEMENT_ID>
          

  <DY>
          

Options:
      --within <WITHIN>
          

      --window <WINDOW>
          [default: 0]

  -h, --help
          Print help
```

## `kg ui drag`

```text
Press an element, drag it onto another, and release. `--at` picks the target's top quarter, middle or bottom quarter. `--hold` keeps the button down: finish with `kg ui drop`, or cancel with `kg ui key escape`

Usage: kg ui drag [OPTIONS] <FROM> <TO>

Arguments:
  <FROM>
          

  <TO>
          

Options:
      --at <AT>
          [default: middle]
          [possible values: top, middle, bottom]

      --within <WITHIN>
          Pick both elements inside the element with this id

      --hold
          

      --window <WINDOW>
          [default: 0]

  -h, --help
          Print help
```

## `kg ui drop`

```text
Release a drag that `kg ui drag --hold` left held, where the pointer is

Usage: kg ui drop [OPTIONS]

Options:
      --window <WINDOW>
          [default: 0]

  -h, --help
          Print help
```

## `kg ui screenshot`

```text
Save a PNG without focusing the window

Usage: kg ui screenshot [OPTIONS] <PATH>

Arguments:
  <PATH>
          

Options:
      --window <WINDOW>
          [default: 0]

  -h, --help
          Print help
```

## `kg ui resize`

```text
Resize an offscreen window, so a narrow state can be captured

Usage: kg ui resize [OPTIONS] <WIDTH> <HEIGHT>

Arguments:
  <WIDTH>
          

  <HEIGHT>
          

Options:
      --window <WINDOW>
          [default: 0]

  -h, --help
          Print help
```

## `kg ui design`

```text
Open the design gallery page in kagan's main window

Usage: kg ui design

Options:
  -h, --help
          Print help
```

## `kg notify`

```text
System notifications

Usage: kg notify [OPTIONS] <COMMAND>

Commands:
  test  Send one test system notification. It is sent even when notifications are off
  help  Print this message or the help of the given subcommand(s)

Options:
      --json
          Print compact JSON; failures print the error envelope

      --connect <TARGET>
          Send commands to a socket path or 127.0.0.1:<port>

      --host <ALIAS>
          Send commands to a paired host alias

      --safe-mode
          Start kagan with plugins paused and built-in views; grants and data are kept

  -h, --help
          Print help
```

## `kg notify test`

```text
Send one test system notification. It is sent even when notifications are off

Usage: kg notify test

Options:
  -h, --help
          Print help
```

## `kg browser`

```text
The Browser tab's page, driven by this thread

Usage: kg browser [OPTIONS] <COMMAND>

Commands:
  open        Give this thread the Browser tab's page and load a URL
  status      The page this thread drives: thread, url, title, and whether the tab is drawn
  snapshot    Controls and text on the page, each control with a ref for the next command
  goto        Load another URL in the page
  back        Go back in the page's history
  forward     Go forward in the page's history
  reload      Load the page again
  click       Click the control with this ref
  hover       Hover the control with this ref
  fill        Set a control's text, or read it from --file
  type        Insert text into the focused control
  press       Press enter, escape, tab, a letter, or an arrow
  select      Choose a <select> option by value or label
  scroll      Scroll the page by dy pixels
  wait        Wait for text, a selector, or the page to finish loading
  console     Read captured console entries, clearing them with --clear
  eval        Evaluate a JavaScript expression in the page and return its JSON result
  screenshot  Capture only the Browser tab's page to a PNG
  close       Stop driving; the page stays as the person's
  tabs        List the Browser's tabs
  tab-new     Open a new Browser tab, optionally at a URL
  tab-select  Select the Browser tab with this id
  tab-close   Close a Browser tab; the active tab when id is omitted
  help        Print this message or the help of the given subcommand(s)

Options:
      --json
          Print compact JSON; failures print the error envelope

      --connect <TARGET>
          Send commands to a socket path or 127.0.0.1:<port>

      --host <ALIAS>
          Send commands to a paired host alias

      --safe-mode
          Start kagan with plugins paused and built-in views; grants and data are kept

  -h, --help
          Print help
```

## `kg browser open`

```text
Give this thread the Browser tab's page and load a URL

Usage: kg browser open [OPTIONS] <URL> <THREAD_ID>

Arguments:
  <URL>
          

  <THREAD_ID>
          [env: KG_THREAD_ID=]

Options:
      --tab <ID>
          

  -h, --help
          Print help
```

## `kg browser status`

```text
The page this thread drives: thread, url, title, and whether the tab is drawn

Usage: kg browser status [OPTIONS] <THREAD_ID>

Arguments:
  <THREAD_ID>
          [env: KG_THREAD_ID=]

Options:
      --tab <ID>
          

  -h, --help
          Print help
```

## `kg browser snapshot`

```text
Controls and text on the page, each control with a ref for the next command

Usage: kg browser snapshot [OPTIONS] <THREAD_ID>

Arguments:
  <THREAD_ID>
          [env: KG_THREAD_ID=]

Options:
      --tab <ID>
          

  -h, --help
          Print help
```

## `kg browser goto`

```text
Load another URL in the page

Usage: kg browser goto [OPTIONS] <URL> <THREAD_ID>

Arguments:
  <URL>
          

  <THREAD_ID>
          [env: KG_THREAD_ID=]

Options:
      --tab <ID>
          

  -h, --help
          Print help
```

## `kg browser back`

```text
Go back in the page's history

Usage: kg browser back [OPTIONS] <THREAD_ID>

Arguments:
  <THREAD_ID>
          [env: KG_THREAD_ID=]

Options:
      --tab <ID>
          

  -h, --help
          Print help
```

## `kg browser forward`

```text
Go forward in the page's history

Usage: kg browser forward [OPTIONS] <THREAD_ID>

Arguments:
  <THREAD_ID>
          [env: KG_THREAD_ID=]

Options:
      --tab <ID>
          

  -h, --help
          Print help
```

## `kg browser reload`

```text
Load the page again

Usage: kg browser reload [OPTIONS] <THREAD_ID>

Arguments:
  <THREAD_ID>
          [env: KG_THREAD_ID=]

Options:
      --tab <ID>
          

  -h, --help
          Print help
```

## `kg browser click`

```text
Click the control with this ref

Usage: kg browser click [OPTIONS] <ref> <THREAD_ID>

Arguments:
  <ref>
          

  <THREAD_ID>
          [env: KG_THREAD_ID=]

Options:
      --tab <ID>
          

  -h, --help
          Print help
```

## `kg browser hover`

```text
Hover the control with this ref

Usage: kg browser hover [OPTIONS] <ref> <THREAD_ID>

Arguments:
  <ref>
          The control's ref from the latest snapshot

  <THREAD_ID>
          [env: KG_THREAD_ID=]

Options:
      --tab <ID>
          

  -h, --help
          Print help
```

## `kg browser fill`

```text
Set a control's text, or read it from --file

Usage: kg browser fill [OPTIONS] --thread-id <THREAD_ID> <ref> [TEXT]

Arguments:
  <ref>
          

  [TEXT]
          The text. Omit it when `--file` is set

Options:
      --file <PATH>
          Read the text from this path, or `-` for stdin

      --tab <ID>
          

      --thread-id <THREAD_ID>
          [env: KG_THREAD_ID=]

  -h, --help
          Print help
```

## `kg browser type`

```text
Insert text into the focused control

Usage: kg browser type [OPTIONS] <TEXT> <THREAD_ID>

Arguments:
  <TEXT>
          

  <THREAD_ID>
          [env: KG_THREAD_ID=]

Options:
      --tab <ID>
          

  -h, --help
          Print help
```

## `kg browser press`

```text
Press enter, escape, tab, a letter, or an arrow

Usage: kg browser press [OPTIONS] <KEY> <THREAD_ID>

Arguments:
  <KEY>
          

  <THREAD_ID>
          [env: KG_THREAD_ID=]

Options:
      --tab <ID>
          

  -h, --help
          Print help
```

## `kg browser select`

```text
Choose a <select> option by value or label

Usage: kg browser select [OPTIONS] <ref> <OPTION> <THREAD_ID>

Arguments:
  <ref>
          

  <OPTION>
          

  <THREAD_ID>
          [env: KG_THREAD_ID=]

Options:
      --tab <ID>
          

  -h, --help
          Print help
```

## `kg browser scroll`

```text
Scroll the page by dy pixels

Usage: kg browser scroll [OPTIONS] <DY> <THREAD_ID>

Arguments:
  <DY>
          

  <THREAD_ID>
          [env: KG_THREAD_ID=]

Options:
      --tab <ID>
          

  -h, --help
          Print help
```

## `kg browser wait`

```text
Wait for text, a selector, or the page to finish loading

Usage: kg browser wait [OPTIONS] <THREAD_ID>

Arguments:
  <THREAD_ID>
          [env: KG_THREAD_ID=]

Options:
      --text <SUBSTR>
          Wait until visible page text contains this

      --selector <CSS>
          Wait until this CSS selector matches an element

      --timeout-ms <MS>
          How long to wait, in milliseconds (at most 30000)
          
          [default: 10000]

      --tab <ID>
          

  -h, --help
          Print help
```

## `kg browser console`

```text
Read captured console entries, clearing them with --clear

Usage: kg browser console [OPTIONS] <THREAD_ID>

Arguments:
  <THREAD_ID>
          [env: KG_THREAD_ID=]

Options:
      --clear
          

      --tab <ID>
          

  -h, --help
          Print help
```

## `kg browser eval`

```text
Evaluate a JavaScript expression in the page and return its JSON result

Usage: kg browser eval [OPTIONS] <JS> <THREAD_ID>

Arguments:
  <JS>
          

  <THREAD_ID>
          [env: KG_THREAD_ID=]

Options:
      --tab <ID>
          

  -h, --help
          Print help
```

## `kg browser screenshot`

```text
Capture only the Browser tab's page to a PNG

Usage: kg browser screenshot [OPTIONS] <THREAD_ID>

Arguments:
  <THREAD_ID>
          [env: KG_THREAD_ID=]

Options:
      --path <PATH>
          File to write. Omit to write under the data directory

      --tab <ID>
          

  -h, --help
          Print help
```

## `kg browser close`

```text
Stop driving; the page stays as the person's

Usage: kg browser close <THREAD_ID>

Arguments:
  <THREAD_ID>
          [env: KG_THREAD_ID=]

Options:
  -h, --help
          Print help
```

## `kg browser tabs`

```text
List the Browser's tabs

Usage: kg browser tabs <THREAD_ID>

Arguments:
  <THREAD_ID>
          [env: KG_THREAD_ID=]

Options:
  -h, --help
          Print help
```

## `kg browser tab-new`

```text
Open a new Browser tab, optionally at a URL

Usage: kg browser tab-new [OPTIONS] <THREAD_ID>

Arguments:
  <THREAD_ID>
          [env: KG_THREAD_ID=]

Options:
      --url <URL>
          

  -h, --help
          Print help
```

## `kg browser tab-select`

```text
Select the Browser tab with this id

Usage: kg browser tab-select <id> <THREAD_ID>

Arguments:
  <id>
          

  <THREAD_ID>
          [env: KG_THREAD_ID=]

Options:
  -h, --help
          Print help
```

## `kg browser tab-close`

```text
Close a Browser tab; the active tab when id is omitted

Usage: kg browser tab-close [OPTIONS] <THREAD_ID>

Arguments:
  <THREAD_ID>
          [env: KG_THREAD_ID=]

Options:
      --tab <ID>
          

  -h, --help
          Print help
```

## `kg diff`

```text
A thread environment's diff. Reads git and never writes the worktree

Usage: kg diff [OPTIONS] <COMMAND>

Commands:
  list         Changed files in a scope
  show         One file's diff and its new side
  commits      Commits that can be reviewed, newest first
  open         Open the Changes/Review view in the window
  annotate     Attach an inline annotation to a diff line or range
  annotations  List active agent annotations
  clear        Remove agent annotations by id, path or all
  help         Print this message or the help of the given subcommand(s)

Options:
      --json
          Print compact JSON; failures print the error envelope

      --connect <TARGET>
          Send commands to a socket path or 127.0.0.1:<port>

      --host <ALIAS>
          Send commands to a paired host alias

      --safe-mode
          Start kagan with plugins paused and built-in views; grants and data are kept

  -h, --help
          Print help
```

## `kg diff list`

```text
Changed files in a scope

Usage: kg diff list [OPTIONS] --scope <SCOPE> <THREAD_ID>

Arguments:
  <THREAD_ID>
          [env: KG_THREAD_ID=]

Options:
      --scope <SCOPE>
          [possible values: uncommitted, branch, commit]

      --base <BASE>
          

      --rev <REV>
          

      --worktree <PATH>
          

  -h, --help
          Print help
```

## `kg diff show`

```text
One file's diff and its new side

Usage: kg diff show [OPTIONS] --scope <SCOPE> <THREAD_ID> <PATH>

Arguments:
  <THREAD_ID>
          [env: KG_THREAD_ID=]

  <PATH>
          

Options:
      --scope <SCOPE>
          [possible values: uncommitted, branch, commit]

      --base <BASE>
          

      --rev <REV>
          

      --worktree <PATH>
          

  -h, --help
          Print help
```

## `kg diff commits`

```text
Commits that can be reviewed, newest first

Usage: kg diff commits <THREAD_ID>

Arguments:
  <THREAD_ID>
          [env: KG_THREAD_ID=]

Options:
  -h, --help
          Print help
```

## `kg diff open`

```text
Open the Changes/Review view in the window

Usage: kg diff open [OPTIONS] <THREAD_ID> [PATH]

Arguments:
  <THREAD_ID>
          [env: KG_THREAD_ID=]

  [PATH]
          

Options:
      --scope <SCOPE>
          [possible values: uncommitted, branch, commit]

      --base <BASE>
          

      --rev <REV>
          

      --worktree <PATH>
          

      --line <LINE>
          

      --side <SIDE>
          [possible values: old, new]

  -h, --help
          Print help
```

## `kg diff annotate`

```text
Attach an inline annotation to a diff line or range

Usage: kg diff annotate [OPTIONS] --line <LINE> <THREAD_ID> <PATH> <BODY>

Arguments:
  <THREAD_ID>
          [env: KG_THREAD_ID=]

  <PATH>
          

  <BODY>
          

Options:
      --scope <SCOPE>
          [default: uncommitted]
          [possible values: uncommitted, branch, commit]

      --line <LINE>
          

      --end <END>
          

      --side <SIDE>
          [default: new]
          [possible values: old, new]

      --kind <KIND>
          [default: note]
          [possible values: note, warn, issue]

  -h, --help
          Print help
```

## `kg diff annotations`

```text
List active agent annotations

Usage: kg diff annotations [OPTIONS] <THREAD_ID> [PATH]

Arguments:
  <THREAD_ID>
          [env: KG_THREAD_ID=]

  [PATH]
          

Options:
      --scope <SCOPE>
          [possible values: uncommitted, branch, commit]

  -h, --help
          Print help
```

## `kg diff clear`

```text
Remove agent annotations by id, path or all

Usage: kg diff clear [OPTIONS] <THREAD_ID>

Arguments:
  <THREAD_ID>
          [env: KG_THREAD_ID=]

Options:
      --id <ID>
          

      --path <PATH>
          

      --all
          

  -h, --help
          Print help
```

## `kg preview`

```text
One file in the Preview tab, read-only

Usage: kg preview [OPTIONS] <COMMAND>

Commands:
  show  Show one file in the Preview tab
  help  Print this message or the help of the given subcommand(s)

Options:
      --json
          Print compact JSON; failures print the error envelope

      --connect <TARGET>
          Send commands to a socket path or 127.0.0.1:<port>

      --host <ALIAS>
          Send commands to a paired host alias

      --safe-mode
          Start kagan with plugins paused and built-in views; grants and data are kept

  -h, --help
          Print help
```

## `kg preview show`

```text
Show one file in the Preview tab

Usage: kg preview show [OPTIONS] <PATH>

Arguments:
  <PATH>
          File to show. A relative name joins the thread's folder; without a thread it must be absolute

Options:
      --thread-id <THREAD_ID>
          Thread whose folder a relative path joins (defaults to `KG_THREAD_ID`)
          
          [env: KG_THREAD_ID=]

  -h, --help
          Print help
```

## `kg diagnostics`

```text
Write a local diagnostics file

Usage: kg diagnostics [OPTIONS] <COMMAND>

Commands:
  export  Write a local diagnostics file. Refuses to replace an existing file
  help    Print this message or the help of the given subcommand(s)

Options:
      --json
          Print compact JSON; failures print the error envelope

      --connect <TARGET>
          Send commands to a socket path or 127.0.0.1:<port>

      --host <ALIAS>
          Send commands to a paired host alias

      --safe-mode
          Start kagan with plugins paused and built-in views; grants and data are kept

  -h, --help
          Print help
```

## `kg diagnostics export`

```text
Write a local diagnostics file. Refuses to replace an existing file

Usage: kg diagnostics export [OPTIONS]

Options:
      --path <PATH>
          File to write. The parent folder must exist. Omit to write under the data directory

  -h, --help
          Print help
```

## `kg update`

```text
Check for a newer kagan

Usage: kg update [OPTIONS] <COMMAND>

Commands:
  check   Look for a newer kagan on the GitHub releases page now
  status  The running version, how this copy was installed, and what the last check found. Only a person installs an update, from the window
  help    Print this message or the help of the given subcommand(s)

Options:
      --json
          Print compact JSON; failures print the error envelope

      --connect <TARGET>
          Send commands to a socket path or 127.0.0.1:<port>

      --host <ALIAS>
          Send commands to a paired host alias

      --safe-mode
          Start kagan with plugins paused and built-in views; grants and data are kept

  -h, --help
          Print help
```

## `kg update check`

```text
Look for a newer kagan on the GitHub releases page now

Usage: kg update check

Options:
  -h, --help
          Print help
```

## `kg update status`

```text
The running version, how this copy was installed, and what the last check found. Only a person installs an update, from the window

Usage: kg update status

Options:
  -h, --help
          Print help
```

## `kg usage`

```text
Provider usage limits, read live from each signed-in provider when the `usage-limits` preference is on

Usage: kg usage [OPTIONS] <COMMAND>

Commands:
  show     The usage each signed-in provider reported. Asks again when the last answer is over two minutes old
  refresh  Ask each signed-in provider for its usage now
  help     Print this message or the help of the given subcommand(s)

Options:
      --json
          Print compact JSON; failures print the error envelope

      --connect <TARGET>
          Send commands to a socket path or 127.0.0.1:<port>

      --host <ALIAS>
          Send commands to a paired host alias

      --safe-mode
          Start kagan with plugins paused and built-in views; grants and data are kept

  -h, --help
          Print help
```

## `kg usage show`

```text
The usage each signed-in provider reported. Asks again when the last answer is over two minutes old

Usage: kg usage show

Options:
  -h, --help
          Print help
```

## `kg usage refresh`

```text
Ask each signed-in provider for its usage now

Usage: kg usage refresh

Options:
  -h, --help
          Print help
```

