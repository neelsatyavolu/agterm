# agterm's MCP server

`agterm-mcp.bundle.mjs` is the one MCP server agterm gives agents in its tabs (`docs/agterm-mcp.md`):
project memory, other agents, second opinions, tabs and other computers. It is built from agmux's
`sidecar/` (`agterm-mcp.mjs`) with the changes in `scripts/agterm-mcp.patch`. agterm always runs this copy, never one inside an
installed agmux.app, so agmux can be uninstalled. For folders agmux knows, agterm points it at agmux's own
stores in `~/.agmux/projects`, which it reads and writes in the same format as agmux.

This copy is from agmux branch `feat/agterm-mcp`, commit 6016b558. It's under agmux's license (`LICENSE`
here), not agterm's MIT license.

For a rebuild, use a clean copy of the sidecar at that commit. From its directory, apply
`patch -p1 < /path/to/agterm/scripts/agterm-mcp.patch`, run `npm install && npm test && npm run build` (the patch
moves consult-mcp past the version in the lock file, so `npm ci` refuses) and copy
`dist/agterm-mcp.bundle.mjs` here. Check that it still reads memory written by the version before it.


`retired-memory.mjs` handles stale calls only when an agent already has the old server configured.
It has no memory store access. Run `node scripts/memory-check.mjs` from the repository root to test both servers.
