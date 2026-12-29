import AgTermCore
import SwiftUI

// MARK: Agents

struct AgentsPane: View {
    @AppStorage(AgentIntegration.launchAgentKey) private var launchAgent = AgentKind.claude.id
    @AppStorage(AgentIntegration.memoryKey) private var memory = true
    @AppStorage(AgentIntegration.consultKey) private var consult = true
    @AppStorage(PerchLink.mcpKey) private var perch = true
    @AppStorage(PerchLink.openLinksKey) private var perchLinks = true
    @AppStorage(ConnectionResume.enabledKey) private var resumeAfterDrop = true
    @State private var shortcut = AgentIntegration.newAgentTabShortcut
    /// Found off the main thread, since it may wait on your shell's startup files.
    @State private var installed: [AgentKind]?

    /// Checked once when Settings opens.
    private static let mcpStatus: String = {
        let base = "Claude Code, Codex, OpenCode, Kilo Code, Cursor Agent, Amp, Pi and Oh My Pi started in agterm get one MCP server, "
            + "`agterm`: it lets them see and message each other, ask other agents for a second opinion, share a memory for each "
            + "git repo, open and read tabs, and run commands on your paired computers. It doesn't replace or change MCP servers "
            + "you set up yourself. An agent can type only into tabs it opened. "
            + "Start an agent with AGTERM_MCP=0 to leave it out once."
        guard AgentIntegration.mcpBundle() != nil else {
            return "agterm's MCP server is missing (a development build?). " + base
        }
        guard AgentIntegration.findOnPath("node", excluding: nil) != nil else {
            return "It needs Node.js 22 or later, which wasn't found on agterm's PATH; agents' own shells may still find it. " + base
        }
        return base
    }()

    private static let supported = AgentKind.all.map(\.title).joined(separator: ", ")

    /// Checked once when Settings opens.
    private static let perchStatus: String = {
        guard PerchLink.cli() != nil else {
            return "Perch isn't installed. When it is, agents get its browser tools, `perch` works in every tab, and links can open in it."
        }
        return "Each agent works in its own Perch tab group, named after the agent and folder, and its tabs close when it quits. "
            + "Perch asks you before an agent sends, posts, buys or deletes anything. A tab whose agent has Perch tabs open "
            + "shows a globe with the count: click it, or right-click the tab, to bring them forward or close them. "
            + "The `perch` command works in every tab, in that tab's group."
    }()

    var body: some View {
        Form {
            Section {
                LabeledContent("Shortcut") {
                    ShortcutRecorder(shortcut: $shortcut, defaultShortcut: .newAgentTabDefault,
                                     action: #selector(MainWindowController.newDefaultAgentTab))
                }
                .onChange(of: shortcut) { _, new in AgentIntegration.newAgentTabShortcut = new }
                Picker("Starts", selection: $launchAgent) {
                    ForEach(installed ?? AgentKind.all, id: \.self) { Text($0.title).tag($0.id) }
                }
            } header: {
                Text("New agent tab")
            } footer: {
                Footnote("Opens a tab in the current folder and starts the agent there. ⌥⌘1, ⌥⌘2 and ⌥⌘3 start "
                         + "Claude Code, Codex and Grok; Shell → New Tab With Agent and right-clicking + list every agent "
                         + "you have installed. When the agent quits, the shell stays.\n\n"
                         + "Tabs show status, \"needs you\" and lines changed for \(Self.supported).")
            }

            Section {
                Toggle("Continue Claude Code when the connection comes back", isOn: $resumeAfterDrop)
            } header: {
                Text("Dropped connections")
            } footer: {
                Footnote("When Claude Code stops because it couldn't reach Anthropic (no internet, Wi-Fi changing, the Mac "
                         + "sleeping mid-response), agterm checks every few seconds and types \"Continue where you left off.\" "
                         + "once it's back. It won't if you've typed in the tab since.")
            }

            KeepAwakeSection()

            Section {
                Toggle("Project memory", isOn: $memory)
                    .onChange(of: memory) { _, _ in AgentIntegration.installShellIntegration() }
                Toggle("Other agents and second opinions", isOn: $consult)
                    .onChange(of: consult) { _, _ in AgentIntegration.installShellIntegration() }
            } header: {
                Text("agterm's MCP server")
            } footer: {
                Footnote(Self.mcpStatus)
            }

            Section {
                Toggle("Give agents the Perch browser", isOn: $perch)
                    .onChange(of: perch) { _, _ in AgentIntegration.installShellIntegration() }
                Toggle("Open web links in Perch", isOn: $perchLinks)
            } header: {
                Text("Perch")
            } footer: {
                Footnote(Self.perchStatus)
            }
        }
        .task { installed = await AgentsPane.findInstalled() }
    }

    static func findInstalled() async -> [AgentKind]? {
        await Task.detached { () -> [AgentKind]? in
            _ = QuickCommandRunner.shared.installed()
            return AgentIntegration.installedAgents()
        }.value
    }
}

// MARK: Permissions

struct PermissionsPane: View {
    @State private var installed: [AgentKind]?

    var body: some View {
        Form {
            Section {
                let skippable = (installed ?? [.claude, .codex, .grok]).filter { $0.bypassFlags != nil }
                ForEach(skippable, id: \.self) { BypassToggle(agent: $0) }
            } header: {
                Text("Skip permission prompts")
            } footer: {
                Footnote("Agents you start in agterm run commands and edit files without asking first. Codex's flag also "
                         + "turns off its sandbox. Runs where you pass a permission flag yourself are left as they are. "
                         + "Installed agents with no such flag aren't listed.")
            }
        }
        .task { installed = await AgentsPane.findInstalled() }
    }
}

/// One agent's "skip permission prompts" switch, with the flag it adds.
private struct BypassToggle: View {
    let agent: AgentKind
    @AppStorage private var on: Bool

    init(agent: AgentKind) {
        self.agent = agent
        _on = AppStorage(wrappedValue: false, AgentIntegration.bypassKey(agent))
    }

    var body: some View {
        Toggle(isOn: $on) {
            HStack(spacing: 8) {
                Text(agent.title)
                Text((agent.bypassFlags ?? []).joined(separator: " "))
                    .font(.system(.caption, design: .monospaced))
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .truncationMode(.middle)
            }
        }
        // Agents other than Claude Code and Codex only get a wrapper while this is on.
        .onChange(of: on) { _, _ in AgentIntegration.installShellIntegration() }
    }
}

// MARK: Command (⌘K)

struct CommandPane: View {
    @AppStorage(QuickCommandRunner.modelKey) private var model = "auto"
    /// Found off the main thread, since it may wait on your shell's startup files.
    @State private var installed: Set<QuickModel>?

    var body: some View {
        Form {
            Section {
                Picker("Model", selection: $model) {
                    Text(automaticLabel).tag("auto")
                    Divider()
                    ForEach(QuickModel.allCases, id: \.self) { option in
                        Text(label(option)).tag(option.rawValue)
                    }
                }
            } header: {
                Text("⌘K writes a command")
            } footer: {
                Footnote("Press ⌘K in a tab and describe what you want. ⏎ puts the command at your prompt so you can "
                         + "check it; ⌘⏎ runs it. agterm asks through the CLI you're already signed in to, using its fastest "
                         + "setting: Claude Haiku (about 2.5 s), Codex Luna at low effort (about 4 s) or Grok at low effort "
                         + "(about 5 s). Automatic uses the first one installed, in that order.\n\n"
                         + "The model gets your request, the tab's folder, your shell and the tab's last \(QuickCommand.outputLines) "
                         + "lines, scrollback included, so it sees the commands you ran and what they printed. It has no tools, so it can't read files or run anything, and the "
                         + "conversation isn't kept in the CLI's history.")
            }
        }
        .task {
            let found = await Task.detached { QuickCommandRunner.shared.installed() }.value
            installed = found
        }
    }

    private var automaticLabel: String {
        guard let installed else { return "Automatic" }
        guard let pick = QuickCommand.pick(preferred: nil, installed: installed) else { return "Automatic (none installed)" }
        return "Automatic (\(pick.title))"
    }

    private func label(_ option: QuickModel) -> String {
        guard let installed, !installed.contains(option) else { return option.title }
        return option.title + " (not installed)"
    }
}

// MARK: Teams & Phone

struct ConnectionsPane: View {
    var body: some View {
        Form {
            TeamsSection(account: .shared)
            MyMachinesSection(account: .shared, machines: .shared)
            TeamSessionsSection(account: .shared, sessions: .shared)
            PhoneSection(remote: .shared)
        }
    }
}
