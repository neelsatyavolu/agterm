import AgTermCore
import Foundation
import SwiftTerm

/// Types a message into a tab's agent without touching what you were writing there: your keys
/// wait, your draft is put away, the message is sent, then the draft and your keys come back.
@MainActor
struct AgentDelivery {
    enum Outcome: Equatable { case delivered, exited, asking, writing }

    let tab: TerminalSession
    let agent: String
    /// The same agent is still in the foreground, so nothing can land at a shell prompt.
    let stillThere: () -> Bool

    /// To the agent in `tab` now, for as long as it's that one; nil when there is none.
    init?(to tab: TerminalSession) {
        guard let agent = tab.agentName else { return nil }
        self.init(tab: tab, agent: agent) { [weak tab] in
            tab?.pollProcess()
            return tab?.agentName == agent
        }
    }

    init(tab: TerminalSession, agent: String, stillThere: @escaping () -> Bool) {
        (self.tab, self.agent, self.stillThere) = (tab, agent, stillThere)
    }

    func send(_ text: String) async -> Outcome {
        guard stillThere() else { return .exited }
        // Enter would pick the highlighted answer, usually "Yes".
        guard !tab.isAsking else { return .asking }
        tab.view.holdInput()
        let outcome = await type(text)
        // Keys meant for your draft must not answer a prompt or run in a shell instead.
        tab.view.releaseInput(discard: !stillThere() || tab.isAsking)
        return outcome
    }

    private func type(_ text: String) async -> Outcome {
        // What you typed just before is still on its way to the screen.
        await pause(0.15)
        var draft: DraftKeys?
        switch tab.inputBox() {
        case .empty, .unknown: break
        case .cutOff: return .writing
        case .draft:
            guard let keys = DraftKeys.of(agent), !tab.hasStash() else { return .writing }
            guard stillThere() else { return .exited }
            tab.view.sendPastHold(keys.putAway)
            guard await becomesEmpty() else { return .writing }
            draft = keys
        }
        guard stillThere() else { return .exited }
        // As one paste where the agent takes them: a long message otherwise reaches it in pieces.
        tab.view.sendPastHold("\u{15}" + DropText.wrap(ChatInput.closingList(text), bracketed: tab.view.getTerminal().bracketedPasteMode))
        await pause(0.3)
        guard stillThere() else {
            tab.view.sendPastHold("\u{15}")
            return .exited
        }
        guard !tab.isAsking else { return .asking }
        tab.view.sendPastHold("\r")
        // Claude Code and Grok put your draft back themselves, so what's in their box then is yours.
        if draft?.bringBack.isEmpty != true { await pressEnterUntilSent() }
        if let draft {
            await pause(0.3)
            for key in draft.bringBack where stillThere() && !tab.isAsking {
                tab.view.sendPastHold(key)
                await pause(0.1)
            }
        }
        return .delivered
    }

    /// An agent can take Enter as part of the text or for a list it has open, leaving the message
    /// in its box. On an empty box Enter does nothing.
    private func pressEnterUntilSent() async {
        for _ in 0..<2 {
            await pause(0.5)
            guard tab.inputBox() == .draft, stillThere(), !tab.isAsking else { return }
            tab.view.sendPastHold("\r")
        }
    }

    private func becomesEmpty() async -> Bool {
        for _ in 0..<10 {
            await pause(0.1)
            if tab.inputBox() == .empty { return true }
        }
        return false
    }

    private func pause(_ seconds: Double) async { try? await Task.sleep(for: .seconds(seconds)) }
}

extension TerminalSession {
    /// The live screen, wherever you've scrolled to.
    private func inputRows() -> [InputBox.Row] {
        let terminal = view.getTerminal()
        let top = terminal.buffer.screenTop
        // Antigravity's placeholder is grey, not dim like the others'.
        let greyIsPlaceholder = agentName == "agy"
        return (top..<top + terminal.rows).map { row in
            guard let line = terminal.getScrollInvariantLine(row: row) else { return .init(text: [], dim: []) }
            let cells = (0..<min(terminal.cols, line.count)).map { line[$0] }
            return .init(text: cells.map { terminal.getCharacter(for: $0) }, dim: cells.map {
                $0.attribute.style.contains(.dim) || greyIsPlaceholder && $0.attribute.fg == .ansi256(code: 8)
            })
        }
    }

    func inputBox() -> InputBox {
        let cursor = view.getTerminal().getCursorLocation()
        return InputBox.read(inputRows(), x: cursor.x, y: cursor.y)
    }

    func hasStash() -> Bool { InputBox.hasStash(inputRows()) }
}
