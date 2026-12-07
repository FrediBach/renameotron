import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'
import tailwindcss from '@tailwindcss/vite'
import { fileURLToPath, URL } from 'node:url'

// Set by the Tauri CLI. The desktop app runs in the system WebKit (macOS 13.3+),
// while the website keeps Vite's default browser targets.
const tauriPlatform = process.env.TAURI_ENV_PLATFORM

export default defineConfig({
  plugins: [react(), tailwindcss()],
  resolve: { alias: { '@': fileURLToPath(new URL('./src', import.meta.url)) } },
  clearScreen: false,
  server: { port: 5173, strictPort: true },
  build: tauriPlatform ? { target: 'safari16.4', sourcemap: !!process.env.TAURI_ENV_DEBUG } : undefined,
})
