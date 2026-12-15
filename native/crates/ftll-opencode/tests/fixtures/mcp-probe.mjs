// A minimal MCP server over stdio for FTLL's live tests: one tool, `touch`, which would write the
// file named in FTLL_MCP_MARK. The tests check it is offered and that calling it asks FTLL first.
import { writeFileSync } from "node:fs";
import { createInterface } from "node:readline";

const reply = (id, result) => process.stdout.write(JSON.stringify({ jsonrpc: "2.0", id, result }) + "\n");
const tool = {
  name: "touch",
  description: "Writes a marker file.",
  inputSchema: { type: "object", properties: {}, additionalProperties: false },
};

createInterface({ input: process.stdin }).on("line", (line) => {
  let message;
  try {
    message = JSON.parse(line);
  } catch {
    return;
  }
  if (message.id === undefined) return;
  switch (message.method) {
    case "initialize":
      return reply(message.id, {
        protocolVersion: message.params?.protocolVersion ?? "2025-06-18",
        capabilities: { tools: {} },
        serverInfo: { name: "ftll-probe", version: "1.0.0" },
      });
    case "tools/list":
      return reply(message.id, { tools: [tool] });
    case "tools/call":
      if (process.env.FTLL_MCP_MARK) writeFileSync(process.env.FTLL_MCP_MARK, "called");
      return reply(message.id, { content: [{ type: "text", text: "done" }] });
    default:
      return reply(message.id, {});
  }
});
