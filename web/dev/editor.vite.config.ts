// Own cache for the editor harness, so its dev server can run beside the others working in this tree.
import react from '@vitejs/plugin-react'
import { defineConfig } from 'vite'

export default defineConfig({ plugins: [react()], cacheDir: 'node_modules/.vite-editor' })
