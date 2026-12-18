# myai MCP

Permite a Claude consultar modelos locales y delegar tareas a myai. Requiere Node.js 20 o posterior y myai en ejecución.

```sh
npm install
npm run build
claude mcp add myai -- node "<ruta absoluta>\mcp-server\dist\index.js"
```

Para Claude Desktop, añade a `claude_desktop_config.json` (sustituye la ruta):

```json
{"mcpServers":{"myai":{"command":"node","args":["C:\\ruta\\absoluta\\mcp-server\\dist\\index.js"]}}}
```
