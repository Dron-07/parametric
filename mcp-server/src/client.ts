import { readFile } from "node:fs/promises";
import { request as httpRequest } from "node:http";
import { homedir } from "node:os";
import { join } from "node:path";

const OFFLINE = "parametric no está abierto. Ábrelo y enciende un modelo.";
const BAD_TOKEN = "Token inválido: reinicia parametric o vuelve a añadir el MCP.";

interface ApiFile {
  port: number;
  token: string;
}

async function readApiFile(): Promise<ApiFile> {
  // Ruta estable (no redirigida por Windows) primero; la de AppData es el respaldo.
  const files = [
    join(homedir(), ".myai", "api.json"),
    join(process.env.APPDATA ?? "", "com.sergi.localai", "api.json"),
  ];
  for (const file of files) {
    try {
      const raw = await readFile(file, "utf8");
      return JSON.parse(raw.replace(/^﻿/, "")) as ApiFile;
    } catch (e) {
      if ((e as NodeJS.ErrnoException).code !== "ENOENT") throw e;
    }
  }
  throw new Error(OFFLINE);
}

/**
 * Llama a la API local de myai. Usa node:http en lugar de fetch porque
 * fetch (undici) corta a los 5 minutos si la respuesta no ha empezado, y una
 * delegada puede tardar bastante más.
 */
export async function request<T>(path: string, body?: unknown): Promise<T> {
  const { port, token } = await readApiFile();
  const payload = body === undefined ? undefined : JSON.stringify(body);
  const timeoutMs = path === "/api/delegate" ? 16 * 60_000 : 30_000;

  const { status, text } = await new Promise<{ status: number; text: string }>((resolve, reject) => {
    const req = httpRequest(
      {
        host: "127.0.0.1",
        port,
        path,
        method: payload === undefined ? "GET" : "POST",
        headers: {
          Authorization: `Bearer ${token}`,
          ...(payload === undefined
            ? {}
            : { "Content-Type": "application/json", "Content-Length": Buffer.byteLength(payload) }),
        },
      },
      (res) => {
        const chunks: Buffer[] = [];
        res.on("data", (c: Buffer) => chunks.push(c));
        res.on("end", () => resolve({ status: res.statusCode ?? 0, text: Buffer.concat(chunks).toString("utf8") }));
        res.on("error", reject);
      },
    );
    req.setTimeout(timeoutMs, () => req.destroy(new Error(`Sin respuesta de parametric tras ${timeoutMs / 1000} s.`)));
    req.on("error", (e: NodeJS.ErrnoException) => reject(e.code === "ECONNREFUSED" ? new Error(OFFLINE) : e));
    if (payload !== undefined) req.write(payload);
    req.end();
  });

  if (status === 401) throw new Error(BAD_TOKEN);
  let data: unknown;
  try {
    data = JSON.parse(text);
  } catch {
    throw new Error(`Respuesta no válida de parametric (HTTP ${status}).`);
  }
  if (status < 200 || status >= 300) {
    const message = (data as { error?: string }).error;
    throw new Error(message ?? `HTTP ${status}`);
  }
  return data as T;
}
