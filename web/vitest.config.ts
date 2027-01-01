import path from 'node:path'
import { defineConfig, mergeConfig } from 'vitest/config'
import viteConfig from './vite.config.ts'

// The tests run what the build runs, the React Compiler included.
export default mergeConfig(
  viteConfig,
  defineConfig({
    // Under Node this resolves to its server build, which never lays out a panel.
    resolve: {
      alias: {
        'react-resizable-panels': path.resolve(import.meta.dirname, 'node_modules/react-resizable-panels/dist/react-resizable-panels.browser.js'),
      },
    },
    test: { environment: 'jsdom', include: ['src/**/*.test.{ts,tsx}'], setupFiles: ['./src/test/setup.ts'], css: { include: /src\/index\.css/ } },
  }),
)
