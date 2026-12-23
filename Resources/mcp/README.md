# agterm's MCP server

`agterm-mcp.bundle.mjs` is the one MCP server agterm gives agents in its tabs (`docs/agterm-mcp.md`):
project memory, other agents, second opinions, tabs and other computers. It is built from agmux's
`sidecar/` (`agterm-mcp.mjs`) and copied here unchanged. agterm always runs this copy, never one inside an
installed agmux.app, so agmux can be uninstalled. For folders agmux knows, agterm points it at agmux's own
stores in `~/.agmux/projects`, which it reads and writes in the same format as agmux.

This copy is from agmux branch `feat/agterm-mcp`, commit 6ec9159c. It's under agmux's license (`LICENSE`
here), not agterm's MIT license.

To update: `cd ../agmux/sidecar && npm ci && npm test && npm run build`, then copy
`dist/agterm-mcp.bundle.mjs` here. Check that it still reads memory written by the version before it.
