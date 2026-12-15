import tailwindcss from '@tailwindcss/vite'
import react from '@vitejs/plugin-react'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { defineConfig } from 'vite'

const rootDir = fileURLToPath(new URL('.', import.meta.url))

export default defineConfig({
  plugins: [react(), tailwindcss()],
  resolve: {
    alias: {
      '@': resolve(rootDir, 'src'),
    },
    dedupe: ['react', 'react-dom'],
  },
  server: {
    host: '127.0.0.1',
    port: 5173,
    proxy: {
      '/api': {
        target: 'http://127.0.0.1:17420',
        changeOrigin: false,
      },
      '/auth': {
        target: 'http://127.0.0.1:17420',
        changeOrigin: false,
      },
    },
  },
  build: {
    outDir: 'dist',
    emptyOutDir: true,
    sourcemap: false,
    rolldownOptions: {
      output: {
        codeSplitting: {
          groups: [
            {
              name: 'vendor-react',
              test: /node_modules\/(react|react-dom|scheduler)\//,
              priority: 30,
            },
            {
              name: 'vendor-ui',
              test: /node_modules\/(radix-ui|@radix-ui|@remixicon|sonner)\//,
              priority: 25,
            },
            {
              name: 'vendor-recharts',
              test: /node_modules\/(recharts|d3-|victory-vendor)/,
              priority: 20,
            },
            {
              name: 'vendor-table',
              test: /node_modules\/@tanstack\//,
              priority: 18,
            },
            {
              name: 'vendor-xyflow',
              test: /node_modules\/(@xyflow|@dagrejs|zustand)\//,
              priority: 15,
            },
          ],
        },
      },
    },
  },
})
