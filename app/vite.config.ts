/// <reference types="vitest/config" />
import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'

// https://tauri.app/start/frontend/vite/
export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: {
    port: 1421,
    strictPort: true,
    // Help → License shows the repo's own LICENSE file.
    fs: { allow: ['..'] },
    // The Flatpak build folders link into the whole host system: watching them hangs the dev server.
    watch: { ignored: ['**/src-tauri/**', '**/flatpak-build/**', '**/flatpak-repo/**', '**/.flatpak-builder/**'] },
  },
  test: { environment: 'node' },
})
