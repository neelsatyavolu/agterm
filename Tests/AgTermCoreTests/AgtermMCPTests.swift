import XCTest
@testable import AgTermCore

final class AgtermMCPTests: XCTestCase {
    func testServerNameStepsAsideForTheUsersOwn() {
        XCTAssertEqual(AgtermMCP.serverName(configured: ["consult", "agmux-memory"]), "agterm")
        XCTAssertEqual(AgtermMCP.serverName(configured: ["agterm"]), "agterm-app")
    }

    func testInstructionsCoverWhatTheServerHas() {
        let all = AgtermMCP.instructions(server: "agterm", agents: true, memory: "- [fact] X", configured: ["context7"])
        XCTAssertTrue(AgentLaunch.isAgtermInstructions(all))
        for part in ["`list_sessions`", "`memory_search`", "`handoff_write`", "- [fact] X", "`open_tab`"] { XCTAssertTrue(all.contains(part), part) }
        XCTAssertFalse(all.contains("set up separately"))
        XCTAssertFalse(all.contains("session_upsert"), "the old tool names are gone")

        let bare = AgtermMCP.instructions(server: "agterm", agents: false, memory: nil, configured: [])
        XCTAssertFalse(bare.contains("list_sessions"))
        XCTAssertFalse(bare.contains("Project memory"))
        XCTAssertTrue(AgtermMCP.instructions(server: "agterm", agents: false, memory: "", configured: []).contains("Nothing is saved"))
    }

    func testInstructionsSayWhichServerToUseWhenTheUserHasSeparateOnes() {
        let text = AgtermMCP.instructions(server: "agterm", agents: true, memory: nil, configured: ["agmux-memory", "consult"])
        XCTAssertTrue(text.contains("`consult`, which the user set up separately"))
        XCTAssertTrue(text.contains("`agmux-memory` is retired"))
    }

    func testOnlyConfiguredLegacyMemoryIsShadowed() {
        let own = MCPServer(name: "agterm-app", command: "node", args: ["/some path/mcp/agterm-mcp.bundle.mjs"],
                            env: ["AGMUX_PROJECT_ID": "repo"])
        XCTAssertNil(AgtermMCP.retiredMemory(for: own, configured: ["consult"]))
        let stub = AgtermMCP.retiredMemory(for: own, configured: ["agmux-memory"])
        XCTAssertEqual(stub, MCPServer(name: "agmux-memory", command: "node",
                                      args: ["/some path/mcp/retired-memory.mjs", "agterm-app"], env: [:]))
    }

    func testInlineConfigPreservesOtherSettingsAndRetiresOnlyLegacyMemory() throws {
        let old = #"{"theme":"paper","mcp":{"other":{},"agmux-memory":{"command":["old"]}},"instructions":["one"]}"#
        let server = MCPServer(name: "agmux-memory", command: "node", args: ["retired-memory.mjs"], env: [:])
        let json = try XCTUnwrap(AgentMCPLaunch.openCodeConfig(servers: [server], instructionsFile: "two", existing: old))
        XCTAssertEqual(AgentMCPLaunch.serverNames(Data(json.utf8), key: "mcp"), ["other", "agmux-memory"])
        XCTAssertTrue(json.contains(#""instructions":["one","two"]"#))
        XCTAssertTrue(json.contains(#""theme":"paper""#))
        XCTAssertFalse(json.contains(#""old""#))
        XCTAssertNil(AgentMCPLaunch.openCodeConfig(servers: [server], instructionsFile: nil, existing: "bad"))
    }

    func testReopenedTabsFromOlderVersionsStillDropTheirInstructions() {
        XCTAssertTrue(AgentLaunch.isAgtermInstructions("## Project memory (agmux-memory)\nThis repo…"))
        XCTAssertTrue(AgentLaunch.isAgtermInstructions("## Other agents on this Mac (consult)\nYou are…"))
    }

    func testStartLineReadsThePromptFromAFile() throws {
        let claude = try XCTUnwrap(AgentKind.named("claude")), gemini = try XCTUnwrap(AgentKind.named("gemini"))
        XCTAssertEqual(AgtermMCP.startLine(agent: claude, promptFile: nil), "claude")
        XCTAssertEqual(AgtermMCP.startLine(agent: claude, promptFile: "/t/p.txt"), "claude \"$(cat /t/p.txt)\"")
        XCTAssertEqual(AgtermMCP.startLine(agent: gemini, promptFile: "/t/p.txt"), "gemini -i \"$(cat /t/p.txt)\"")
        XCTAssertNil(AgtermMCP.startLine(agent: try XCTUnwrap(AgentKind.named("goose")), promptFile: "/t/p.txt"))
    }

    func testKeys() {
        XCTAssertEqual(AgtermMCP.key("ctrl-c"), "\u{3}")
        XCTAssertNil(AgtermMCP.key("f1"))
    }
}
