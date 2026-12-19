import antfu from '@antfu/eslint-config'

export default antfu(
  {
    unocss: true,
    formatters: true,
    ignores: [
      'apps/macos/**',
      'apps/windows/**',
      'apps/mobile/www/**',
      'addons/**',
      'crates/**',
      'target/**',
      'Cargo.toml',
      'Cargo.lock',
    ],
  },
  {
    rules: {
      // Keep compact coordinate arrays and brush presets readable under config v10.
      'antfu/reasonable-newline': 'off',
      // Shared cross-workspace dependencies live in `pnpm-workspace.yaml` catalog,
      // while single-package dependencies stay declared locally in their own manifest.
      // `json-valid-catalog` still validates every `catalog:` reference.
      'pnpm/json-enforce-catalog': 'off',
    },
  },
  {
    files: ['packages/collaboration/**/*.{ts,tsx,js}'],
    rules: {
      'no-restricted-imports': ['error', {
        patterns: [
          {
            group: ['saier', 'saier/*', '@saier/pixi', '@saier/pixi/*', '../../site/*', '../../../site/*'],
            message: 'Activity contracts must not depend on Painter, Pixi, or site implementation modules.',
          },
        ],
      }],
    },
  },
)
