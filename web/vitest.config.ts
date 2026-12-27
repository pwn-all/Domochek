import { playwright } from '@vitest/browser-playwright'
import { mergeConfig } from 'vite'
import { defineConfig } from 'vitest/config'
import { cutHub, freshHub, HUB, pluginFile, wakeHub, wallbox } from './test/hub.ts'
import vite from './vite.config.ts'

export default mergeConfig(vite, defineConfig({
  server: { proxy: { '/api': { target: HUB, ws: true } } },
  test: {
    coverage: { provider: 'v8', include: ['src/**/*.{ts,tsx}'], exclude: ['src/**/*.test.ts', 'src/main.tsx'], reporter: ['text-summary', 'json-summary', 'json'], thresholds: { lines: 90 } },
    projects: [
      // Node by itself would take the CommonJS build of it, and with it the deprecated one of three.
      { extends: true, resolve: { alias: { '@react-three/fiber': '@react-three/fiber/dist/react-three-fiber.esm.js' } }, test: { name: 'logic', include: ['src/**/*.test.ts'], server: { deps: { inline: [/@react-three/] } } } },
      {
        extends: true,
        // The pages as people see them: in a browser, with a hub behind them that is started for it.
        test: {
          name: 'pages', include: ['test/**/*.test.tsx'], fileParallelism: false, hookTimeout: 60_000,
          // The machines of GitHub draw the house with two slow cores.
          testTimeout: process.env.CI ? 120_000 : 30_000, expect: { poll: { timeout: process.env.CI ? 30_000 : 10_000 } },
          browser: {
            enabled: true, headless: true, screenshotFailures: false, viewport: { width: 1470, height: 830 }, commands: { freshHub, cutHub, wakeHub, wallbox, pluginFile },
            provider: playwright({ launchOptions: { ...(process.env.CHROME ? { executablePath: process.env.CHROME } : { channel: 'chrome' }), args: ['--use-angle=swiftshader', '--enable-unsafe-swiftshader', '--ignore-gpu-blocklist'] } }),
            instances: [{ browser: 'chromium' }],
          },
        },
      },
    ],
  },
}))
