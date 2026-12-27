import react from '@vitejs/plugin-react'
import { defineConfig } from 'vite'

export default defineConfig({
  plugins: [react()],
  build: { target: 'es2023', chunkSizeWarningLimit: 1200 },
  // The words of the assistant lie beside the hub.
  server: { fs: { allow: ['.', '../src/assistant/lang'] }, proxy: { '/api': { target: process.env.DOMOCHEK_URL ?? 'http://localhost:8080', ws: true } } },
})
