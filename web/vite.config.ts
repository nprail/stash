import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'
import path from 'node:path'

const target = process.env.STASH_URL ?? 'http://127.0.0.1:8080'

export default defineConfig({
  plugins: [react()],
  resolve: { alias: { '@': path.resolve(__dirname, 'src') } },
  server: { proxy: { '/api': target, '/mcp': target, '/health': target } },
  build: {
    outDir: 'dist', emptyOutDir: true, sourcemap: false, chunkSizeWarningLimit: 900,
    // the app, plus the bare editor page that native apps host in a web view
    rollupOptions: { input: { main: path.resolve(__dirname, 'index.html'), embed: path.resolve(__dirname, 'embed.html') } },
  },
})
