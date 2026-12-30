# Another computer's tabs in the Mac window

The computer's name beside the traffic lights (`ComputerButton`) switches the window between this Mac's
tabs and those of a paired Windows PC or Mac. The PC's shells stay on the PC; the Mac is one more window on them.

## Link
The same TLS-PSK link as tasks (Settings → Macs & PCs), straight to the PC. No server is involved.
Frames are `SessionWire`'s (`windows-worker/src/wire.rs`), after the usual `auth`:

| Frame | Use |
|-------|-----|
| `hello` (1) | Both ways. agterm-worker.exe and agterm before 1.7 don't answer it, which is how the Mac knows to say "update agterm on the PC" |
| `call` (21), `reply` (22) | JSON `{id, method, params}` and `{id, result}` or `{id, error}` |
| `attach` (5), `attached` (6), `output`, `input`, `exited` | One tab, on a connection of its own. The first `output` repaints the screen with its history |
| `resize` (14) | From the Mac: this window's size. From the PC: another window gave the tab its size |

Methods (`windows/src/mac_view.rs`; the worker refuses any other): `window.tabs {after?, start?}`,
`window.new {like?, profile?, command?}`, `window.close {tab_id, force?}` (without `force`, a tab with a program running answers `running: true` and stays), `window.seen {tab_id}`.
`start: true` opens agterm on the PC if it's closed; only switching to the PC and opening a tab send it.

## What it costs
- `window.tabs` with `after` is answered when the list differs from that stamp, or after 25 s.
- Only the tab on screen is attached. Switching tabs or back to This Mac detaches.
- On This Mac nothing is connected, so the menu shows a PC's tab count only while you're on it.

## Size
The PC sends the grid size before the first screen and again after reconnecting. Opening a tab
on the Mac gives it the Mac window's size once that first screen is drawn (`PcTerminalPane.claimSize`), so it fills
the window. Typing in the other window takes the size; after that, scrolling and resizing the Mac window leave
the grid alone until you type on the Mac or come back to its window. The wheel still reaches a program that scrolls by itself.
The other window scales the display down if needed. When the Mac disconnects while it controls the
size, the worker restores the most recent size it saw from the other window. A PC running 1.7.0
doesn’t send an initial grid, so the Mac may wrap differently until it sees a resize.

If a Windows agent reports `connect EPERM` on the agterm pipe, check whether agterm was started as
administrator. Close the window normally, leaving the sessions helper running, and reopen agterm from
Start as the same user without elevation. Keep the pipe permissions private.

## Terminal answers and the clipboard
The PC answers what programs ask their terminal, so the Mac's view drops its own answers. A program there
can copy to the Mac's clipboard (OSC 52), as over ssh, but not read it.

## Not here
The Changes panel, Chat, splits, renaming and moving tabs, and the timeline are off for a PC's tabs: they
read files and conversations on this Mac. Dropped files and pasted images aren't sent to the PC. On a PC, agterm
doesn't show other computers' tabs yet.

## A Mac's tabs
Another Mac's tabs work the same way, with the same frames and methods. The Mac that shares them has one
difference: its worker (`SessionGateway`, a launchd job) can't attach to a tab, because the sessions helper
allows one window per tab. So it hands the connection to the app's window over a private socket
(`WindowSocket`, `SharedTabs`), and the window passes on what the tab prints and takes what's typed. With
`start: true` the worker opens agterm first.

While the other Mac sets a tab's size, `TerminalView.fixedGrid` draws that size scaled to fit here;
typing here takes the size back. The list is only looked at while a Mac is watching. Macs before 1.8.1 answer
tasks but not `hello`, so the other Mac says to update agterm there.

`scripts/mac-tabs-check.sh <folder>` runs this check with two copies of the debug app.
