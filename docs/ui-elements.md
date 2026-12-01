# UI elements

The app defines a set of interface elements that every platform draws natively.
Plugins supply data through their declarations and draw nothing (owner,
2026-12-01). An element enters the set only when a plugin being built needs it.
The first plugin is Chat, so the set is Chat's.

The browser draws each element with a Svelte component in
[`packages/ui/src/elements`](../packages/ui/src/elements/types.ts). The data
shapes are in `types.ts`. The Apple apps will draw the same data with SwiftUI;
none of that exists yet. The mockup's Chat draws with the same components, so
there is one drawing of each.

## The set

| Element | Data | What the person can do | States and motion |
|---|---|---|---|
| `ListRow` | title, leading mark, time, unread count (quiet when muted), selected | open; menu | hover, selected, press scale |
| `StripTile` | round picture, label, unread count, selected | open | accent ring while open, press scale |
| `Transcript` | entries, count of entries that arrived out of view | scroll; jump to the latest | stays at the end while the reader is there; never moves under a reader who scrolled up; the glide to the end stops at a wheel or a finger |
| `JumpButton` | label, count | press | grows in over `--dur-base`, leaves over `--dur-fast`; its row folds away |
| `DateChip` | the day | none | none |
| `Entry` | author (person, agent with its provider icon and who asked, outside), own, first and last of its group, time, edited, state, quote | open the quoted entry; message menu (button, right click, menu key, hold on touch) | a new entry rises 6 px over `--dur-base`; a waiting one is outlined and becomes the stored one in place |
| `MessageText` | Markdown subset with the writer's line ends; names to pick out | follow a link | a caret blinks at the end of a text still being written; pictures are links and are never fetched |
| `CodeBlock` | code, language | scroll sideways | fades on the side where there is more |
| `ToolCalls` | steps: name, summary, running, done, failed or stopped, output size | fold and unfold | open while a step runs, folds when the last ends, over `--dur-base`; a step rises in |
| `Composer` | text, label, agents (and those waiting for approval), the chosen one, quote, error, busy, running | write; ask an agent; open a review; take off the agent or the quote; Send; Stop | the strips open and close over `--dur-base`; Send turns into Stop in the same circle over `--dur-fast` |
| `Mark`, `Av` | a provider or icon; a name | none | none |

`Reveal` is the composer's folding strip, not an element a plugin can ask for.
Reduced motion makes every transition instant.

## How the browser client chooses them

`apps/web/src/host` maps declarations to elements and names no plugin:

- A kind with `records` is a conversation: `Transcript` and `Entry`. Its
  collections and sidebar rows are `ListRow`; a `strip` view is `StripTile`
  with no heading.
- The composer slot's checked bindings give the `Composer`; the other single
  slot a person picks fills "Ask an agent". The choice lasts one message.
- An agent's mark comes from the `icon` its plugin declares. `claude`, `codex`
  and `gemini` have their own mark.
- The live reply and its tool steps are read from the run log
  ([provider events](provider-protocol.md)).

## The approval screen

Approving a program is the host's own screen, not an element: no plugin draws
or restyles it. "Ask an agent" offers **Review** for an agent that waits for
the space's Owner (never approved, a changed runner image, or changed program
files). The screen shows the program, the image and what it can reach, with
Approve and Decline. The reach section includes the kinds it can read,
the operations it can write or call, and the slots it fills, from the
checked declarations. The host provides a session capability flag for
showing the review and rechecks authority on every approval call.

## Limits of this slice

- Finished tool steps are read with the stored reply after a reload or on
  another device. The host retains at most 32 steps and 32 KiB per reply,
  capped at 4 KiB of metadata per step. An active or stopped run without a
  stored reply uses its live log.
- Not drawn yet, although the mockup shows them: the unread separator, mentions
  and the jump to one, attachments and Attach, and the right panel.
- A chat row shows the title's initials and no muted state: the declarations do
  not say which mark a chat has or which state means muted.
- Decline is not recorded by the host; the review stays offered.
