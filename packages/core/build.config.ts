import { defineBuildConfig } from 'unbuild'

export default defineBuildConfig({
  entries: [
    'src/index',
    { input: 'src/input/index', name: 'input' },
    { input: 'src/brush/index', name: 'brush' },
  ],
  declaration: true,
  clean: true,
  rollup: {
    emitCJS: true,
  },
})
