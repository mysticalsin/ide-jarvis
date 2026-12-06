import react from "@vitejs/plugin-react";
import { defineConfig, loadEnv } from "vite";

export default defineConfig(({ mode }) => {
  const proc = (globalThis as { process?: { cwd: () => string; env: Record<string, string | undefined> } })
    .process;
  const fileEnv = loadEnv(mode, proc?.cwd() ?? ".", "");
  const api = proc?.env.JARVIS_API || fileEnv.JARVIS_API || "http://127.0.0.1:7341";
  return {
    plugins: [react()],
    server: {
      host: "127.0.0.1",
      port: 4173,
      strictPort: true,
      proxy: {
        "/v1": { target: api, ws: true },
      },
    },
    preview: {
      host: "127.0.0.1",
      port: 4173,
      strictPort: true,
      proxy: {
        "/v1": { target: api, ws: true },
      },
    },
    build: {
      sourcemap: false,
      emptyOutDir: true,
      chunkSizeWarningLimit: 4000,
    },
  };
});
