import { defineConfig } from "vitest/config";
import react from "@vitejs/plugin-react";

export default defineConfig({
  plugins: [react()],
  test: {
    environment: "jsdom",
    include: ["src/**/*.test.ts", "src/**/*.test.tsx"],
  },
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
  },
  build: {
    rollupOptions: {
      output: {
        manualChunks(id) {
          if (!id.includes("node_modules")) return;
          if (id.includes("prosemirror")) return "vendor-prosemirror";
          if (id.includes("@tiptap")) return "vendor-tiptap";
          if (id.includes("lucide-react")) return "vendor-icons";
          if (
            id.includes("react-dom") ||
            id.includes("/react/") ||
            id.includes("\\react\\") ||
            id.includes("scheduler")
          ) {
            return "vendor-react";
          }
          if (
            id.includes("@tauri-apps") ||
            id.includes("dompurify") ||
            id.includes("@tanstack") ||
            id.includes("cmdk") ||
            id.includes("sonner") ||
            id.includes("react-resizable-panels")
          ) {
            return "vendor-ui";
          }
          return "vendor-misc";
        },
      },
    },
  },
});
