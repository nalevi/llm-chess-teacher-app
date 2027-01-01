import { svelte } from "@sveltejs/vite-plugin-svelte";
import { defineConfig } from "vitest/config";

export default defineConfig({
  plugins: [svelte()],
  // Tauri expects the window at exactly this address during development.
  server: { port: 5183, strictPort: true },
  // So that Rust's messages stay visible.
  clearScreen: false,
  // Tests need the parts of Svelte that run in a window.
  resolve: process.env.VITEST ? { conditions: ["browser"] } : undefined,
});
