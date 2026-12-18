import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

const proxyTarget = process.env.COFFER_E2E_TCP_URL || "http://127.0.0.1:38479";

export default defineConfig({
  plugins: [react()],
  server: {
    port: 5173,
    strictPort: true,
    proxy: {
      "/v1": {
        target: proxyTarget,
        changeOrigin: false,
        configure: (proxy) => {
          proxy.on("proxyReq", (proxyReq) => {
            proxyReq.removeHeader("origin");
          });
        },
      },
    },
  },
});
