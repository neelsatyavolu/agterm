import Foundation

/// The commands each agent has built in, as its own `/` menu describes them. Claude Code's
/// come from its menu (v2.1), Codex's from its binary (0.167), Grok's from its user guide
/// (`~/.grok/docs/user-guide/04-slash-commands.md`), agl's from `agl/src/tui/app.rs` and
/// Antigravity's from the commands its binary names (agy 1.5). omp's and OpenCode's come from
/// their menus (19.8 and 2.6).
/// A command an older version lacks only gets an "unknown command" from the agent.
enum SlashBuiltins {
    static func list(_ agent: TimelineFeed.Agent) -> [SlashCommand] {
        let pairs: [(String, String)] = switch agent {
        case .claude: claude
        case .codex: codex
        case .grok: grok
        case .agl: agl
        case .agy: agy
        case .pi: pi
        case .omp: omp
        case .opencode: openCode
        default: []
        }
        return pairs.map { SlashCommand($0.0, $0.1) }
    }

    static let pi: [(String, String)] = [
        ("settings", "Open settings"), ("model", "Choose a model"), ("scoped-models", "Choose models to cycle through"),
        ("session", "Show session statistics"), ("name", "Rename this session"), ("tree", "Switch branches"),
        ("fork", "Fork from an earlier message"), ("clone", "Copy the session at this point"),
        ("new", "Start a session"), ("resume", "Choose a session"), ("compact", "Summarize earlier messages"),
        ("copy", "Copy the last reply"), ("export", "Export session history"), ("import", "Open a JSONL session"),
        ("share", "Share the session as a secret GitHub gist"), ("login", "Connect a provider"), ("logout", "Sign out"),
        ("changelog", "Show release notes"), ("hotkeys", "Show keyboard shortcuts"),
        ("reload", "Reload extensions, skills, prompts and themes"), ("quit", "Quit Pi"),
    ]

    static let omp: [(String, String)] = [
        ("settings", "Open settings"), ("model", "Switch model for this session"), ("effort", "Set the thinking level"),
        ("plan", "Toggle plan mode"), ("goal", "Toggle goal mode"), ("new", "Start a new session"),
        ("resume", "Resume a different session"), ("clear", "Clear the context, keeping the session"),
        ("compact", "Compact the session context"), ("shake", "Drop heavy content from context"),
        ("handoff", "Compact with a handoff summary"), ("btw", "Ask a side question"),
        ("tan", "Run a background agent on tangential work"), ("queue", "Queue a message for after the agent yields"),
        ("retry", "Retry the last failed turn"), ("rename", "Rename this session"), ("move", "Move the session to another folder"),
        ("wt", "Move this session into a new worktree"), ("branch", "Rewind to an earlier message"), ("fork", "Fork this session"),
        ("tree", "Switch branches"), ("commit", "Commit only what this agent changed"), ("git", "Open the git view"),
        ("todo", "View or change the todo list"), ("jobs", "Show background jobs"), ("agents", "Open the agents hub"),
        ("context", "Show what fills the context"), ("usage", "Show provider usage and limits"), ("session", "Manage this session"),
        ("tools", "Show the agent's tools"), ("mcp", "Manage MCP servers"), ("skills", "Manage skills"),
        ("extensions", "Manage extensions"), ("plugins", "Manage plugins"), ("memory", "Inspect memory"),
        ("copy", "Copy text or code from the conversation"), ("export", "Export the session to HTML"),
        ("share", "Share the session with an encrypted link"), ("login", "Connect a provider"), ("logout", "Sign out"),
        ("changelog", "Show release notes"), ("hotkeys", "Show keyboard shortcuts"), ("quit", "Quit omp"),
    ]

    static let openCode: [(String, String)] = [
        ("models", "Switch model"), ("agents", "Switch agent"), ("new", "New session"), ("sessions", "Switch session"),
        ("clear", "Clear session"), ("btw", "One-shot answer from the session's context"),
        ("goal", "Keep working until an objective is met"), ("review", "Review changes"), ("init", "Set up AGENTS.md"),
        ("diff", "Open diff viewer"), ("skills", "Skills"), ("mcps", "MCP servers"), ("plugins", "Plugins"),
        ("connect", "Connect an integration"), ("cd", "Change working directory"), ("open", "Open session or project"),
        ("status", "View status"), ("stats", "Usage statistics"), ("usage", "View usage"), ("settings", "Open settings"),
        ("themes", "Switch theme"), ("reload", "Reload configuration"), ("help", "Help"), ("exit", "Exit the app"),
    ]

    static let claude: [(String, String)] = [
        ("add-dir", "Add a new working directory"),
        ("agents", "Manage agent configurations"),
        ("clear", "Clear conversation history and free up context"),
        ("compact", "Clear conversation history but keep a summary in context"),
        ("config", "Open config panel"),
        ("context", "Visualize current context usage"),
        ("copy", "Copy Claude's last response to the clipboard"),
        ("cost", "Show the total cost and duration of the current session"),
        ("doctor", "Diagnose and verify your Claude Code installation and settings"),
        ("effort", "Set the reasoning effort for the model"),
        ("exit", "Exit the REPL"),
        ("export", "Export the current conversation to a file or clipboard"),
        ("fast", "Toggle fast mode"),
        ("feedback", "Submit feedback about Claude Code"),
        ("help", "Show help and available commands"),
        ("hooks", "Manage hook configurations for tool events"),
        ("ide", "Manage IDE integrations and show status"),
        ("init", "Initialize a new CLAUDE.md file with codebase documentation"),
        ("login", "Sign in with your Anthropic account"),
        ("logout", "Sign out from your Anthropic account"),
        ("mcp", "Manage MCP servers"),
        ("memory", "Edit Claude memory files"),
        ("model", "Set the AI model for Claude Code"),
        ("output-style", "Set the output style"),
        ("permissions", "Manage allow and deny tool permission rules"),
        ("plan", "Enter plan mode"),
        ("plugin", "Manage Claude Code plugins"),
        ("pr-comments", "Get comments from a GitHub pull request"),
        ("release-notes", "View release notes"),
        ("rename", "Rename the current conversation"),
        ("resume", "Resume a conversation"),
        ("review", "Review a pull request"),
        ("rewind", "Restore the code and/or conversation to a previous point"),
        ("security-review", "Complete a security review of the pending changes on the current branch"),
        ("skills", "List available skills"),
        ("status", "Show Claude Code status: version, model, account, API connectivity and tool statuses"),
        ("statusline", "Set up Claude Code's status line UI"),
        ("tasks", "List and manage background tasks"),
        ("terminal-setup", "Install Shift+Enter key binding for newlines"),
        ("todos", "List current todo items"),
        ("usage", "Show plan usage limits"),
        ("vim", "Toggle between Vim and Normal editing modes"),
        ("workflows", "Browse running and completed workflows"),
        // Skills bundled with Claude Code, so not on disk.
        ("code-review", "Review the current diff or a pull request for bugs"),
        ("simplify", "Review changed code for reuse and simplification, then apply the fixes"),
        ("loop", "Run a prompt or slash command on a recurring interval"),
        ("schedule", "Create, update, list or run scheduled cloud agents"),
        ("workflow-authoring", "Load the reference for writing Workflow tool scripts"),
    ]

    static let codex: [(String, String)] = [
        ("model", "choose what model and reasoning effort to use"),
        ("permissions", "choose what Codex is allowed to do"),
        ("review", "review my current changes and find issues"),
        ("new", "start a new chat during a conversation"),
        ("resume", "resume a saved chat"),
        ("fork", "fork the current chat"),
        ("rename", "rename the current thread"),
        ("init", "create an AGENTS.md file with instructions for Codex"),
        ("compact", "summarize conversation to prevent hitting the context limit"),
        ("plan", "switch to Plan mode"),
        ("goal", "set or view the goal for a long-running task"),
        ("diff", "show git diff (including untracked files)"),
        ("mention", "mention a file"),
        ("status", "show current session configuration and token usage"),
        ("copy", "copy the last response or part of it"),
        ("skills", "use skills to improve how Codex performs specific tasks"),
        ("mcp", "list MCP tools; use /mcp verbose or /mcp login <name>"),
        ("plugins", "browse plugins"),
        ("hooks", "view and manage lifecycle hooks"),
        ("experimental", "toggle experimental features"),
        ("vim", "toggle Vim mode for the composer"),
        ("statusline", "configure which items appear in the status line"),
        ("theme", "choose a syntax highlighting theme"),
        ("ps", "list background terminals"),
        ("feedback", "send logs to maintainers"),
        ("logout", "log out of Codex"),
        ("quit", "exit Codex"),
    ]

    static let grok: [(String, String)] = [
        ("new", "Start a fresh session and clear the current conversation"),
        ("resume", "Open the session picker to reload a previous session"),
        ("dashboard", "Open the Agent Dashboard"),
        ("compact", "Compress conversation history to reclaim context-window space"),
        ("context", "Show how the context window is used"),
        ("session-info", "Show session details: auth, model, turns and context usage"),
        ("fork", "Branch the current session into a new agent"),
        ("rewind", "Roll the conversation back to an earlier turn"),
        ("copy", "Copy the most recent response to the clipboard"),
        ("export", "Export the conversation to a file or the clipboard"),
        ("quit", "Quit the application"),
        ("home", "Return to the welcome screen"),
        ("delete", "Delete the current session's history"),
        ("rename", "Rename the current session"),
        ("model", "Switch models"),
        ("effort", "Set reasoning effort on the current model"),
        ("context-window", "Set the context window for the current model"),
        ("always-approve", "Skip all permission prompts"),
        ("auto", "Auto-review: a classifier approves safe tools"),
        ("multiline", "Toggle multiline input"),
        ("history", "Search this session's prompts"),
        ("compact-mode", "Toggle compact display"),
        ("density", "Set how much of each tool call the transcript shows"),
        ("vim-mode", "Toggle vim keys"),
        ("edit-prompt", "Open an external editor for the prompt"),
        ("plan", "Enter plan mode"),
        ("view-plan", "Open a preview of the current saved plan"),
        ("memory", "Browse, view and manage saved memories"),
        ("remember", "Save a note to global memory now"),
        ("hooks", "View loaded hooks"),
        ("plugins", "View and install plugins"),
        ("marketplace", "Browse and install plugins"),
        ("skills", "View installed skills"),
        ("imagine", "Generate an image from a text description"),
        ("loop", "Run a prompt on a recurring interval"),
        ("goal", "Set, manage or check an autonomous goal"),
        ("deep-research", "Start a background research workflow"),
        ("workflow", "Launch or manage a saved workflow"),
        ("workflows", "Browse saved workflows"),
        ("theme", "Switch the color theme"),
        ("feedback", "Report an issue or send feedback"),
        ("btw", "Send an aside without interrupting the current task"),
        ("mcps", "Manage MCP servers"),
        ("doctor", "Check the session for terminal and setup issues"),
        ("release-notes", "View release notes for this version"),
        ("docs", "Browse the built-in guides"),
        ("login", "Log in or re-authenticate"),
        ("logout", "Log out"),
        ("usage", "View credit usage or manage billing"),
        ("settings", "Open settings"),
    ]

    static let agl: [(String, String)] = [
        ("models", "Pick a model, or download one"),
        ("model", "Switch to a model by name"),
        ("clear", "Start a new conversation"),
        ("help", "Keys and commands"),
        ("exit", "Quit agl"),
    ]

    static let agy: [(String, String)] = [
        ("add-dir", "Add a working directory"),
        ("agents", "Manage subagents"),
        ("compact", "Summarize the conversation to free up context"),
        ("config", "Open the config panel"),
        ("context", "Show context usage"),
        ("copy", "Copy the last response"),
        ("diff", "Show the changes made in this conversation"),
        ("effort", "Set the reasoning effort"),
        ("fork", "Fork the conversation"),
        ("help", "Show help and available commands"),
        ("hooks", "Manage hooks"),
        ("logout", "Sign out"),
        ("mcp", "Manage MCP servers"),
        ("model", "Switch the model"),
        ("permissions", "Manage tool permissions"),
        ("plan", "Plan before making changes"),
        ("plugin", "Manage plugins"),
        ("quota", "Show your quota"),
        ("resume", "Resume a conversation"),
        ("rewind", "Rewind the conversation to an earlier step"),
        ("settings", "Open settings"),
        ("skills", "List available skills"),
        ("tasks", "List background tasks"),
        ("title", "Rename the conversation"),
        ("usage", "Show usage"),
    ]
}
