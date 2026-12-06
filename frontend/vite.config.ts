import tailwindcss from '@tailwindcss/vite'
import react, { reactCompilerPreset } from '@vitejs/plugin-react'
import babel from '@rolldown/plugin-babel'
import { defineConfig } from 'vitest/config'

// https://vite.dev/config/
export default defineConfig({
  plugins: [
    react(),
    babel({
      presets: [reactCompilerPreset()],
    }),
    tailwindcss(),
  ],
  server: {
    port: 5173,
    strictPort: true,
    // Rust's build folder changes all the time; watching it crashes the dev server.
    watch: { ignored: ['**/src-tauri/**'] },
  },
  test: {},
})
