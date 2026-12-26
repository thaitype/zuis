import path from 'node:path'
import babel from '@rolldown/plugin-babel'
import tailwindcss from '@tailwindcss/vite'
import react, { reactCompilerPreset } from '@vitejs/plugin-react'
import { defineConfig } from 'vite'
import pkg from './package.json' with { type: 'json' }

export default defineConfig({
  define: { __ZUIS_VERSION__: JSON.stringify(pkg.version) },
  plugins: [tailwindcss(), react(), babel({ presets: [reactCompilerPreset()] })],
  resolve: { alias: { '@': path.resolve(import.meta.dirname, 'src') } },
  server: {
    // Used with VITE_API=real. zuisd checks the Host only with ZUIS_AUTH=false.
    // The events socket too; zuisd checks that it comes from its own origin.
    proxy: { '/v1': { target: 'http://127.0.0.1:7420', changeOrigin: true, ws: true, rewriteWsOrigin: true } },
  },
})
