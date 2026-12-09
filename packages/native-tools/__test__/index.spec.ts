import {createSwcExtractor, extractMessages, extractMessagesFromFiles} from '../src-js/index'
import {makeConfig} from '@lingui/conf'
import type {ExtractedMessage, ExtractorType, LinguiConfigNormalized} from '@lingui/conf'
import {describe, expect, test} from 'vitest'
import path from 'path'

test('test bindings', async () => {
  const code = `
  import {t} from '@lingui/core/macro';
  t\`Hello world\`;
  `

  const result = await extractMessages(code, 'test.js')

  // Check that we have no warnings
  // t.is(result.warnings.length, 0, `Expected no warnings, got: ${JSON.stringify(result.warnings)}`)

  expect(result).toMatchInlineSnapshot(`
    {
      "messages": [
        {
          "id": "1nGWAC",
          "message": "Hello world",
          "origin": {
            "column": 4,
            "filename": "test.js",
            "line": 3,
          },
          "placeholders": {},
        },
      ],
      "warnings": [],
    }
  `);
})


test('handle extraction errors gracefully', async () => {
  const invalidCode = 'const x = {'
  await expect(async () => await extractMessages(invalidCode, 'invalid.js'))
    .rejects
    .toThrowError("Parse error")
})

test('reports macro errors and warnings instead of crashing', async () => {
  const withWarning = `
import { Plural } from '@lingui/react/macro';
<Plural {...props} value={count} one="# book" other="# books" />;
`
  const result = await extractMessages(withWarning, 'warning.jsx')
  expect(result.messages).toHaveLength(1)
  expect(result.warnings).toEqual([expect.stringContaining('warning.jsx:3:1: Unsupported Syntax')])

  const withError = `
import { Select } from '@lingui/react/macro';
<Select value={change} _joined={<><b>{name}</b> joined</>} other="Unknown" />;
`
  await expect(extractMessages(withError, 'error.jsx'))
    .rejects
    .toThrowError('Fragments are not supported as `Select` options')
})


test('parses decorators by default', async () => {
  const code = `
import { t } from '@lingui/core/macro';
@Injectable()
class Service {
  label = t\`Hello\`;
}
`
  const result = await extractMessages(code, 'service.ts')

  expect(result.warnings).toEqual([])
  expect(result.messages.map((m) => m.message)).toEqual(['Hello'])
})

test('parser options: should parse jsx', async () => {
  const code = `const t = <div>Hello</div>`

  await extractMessages(code, 'test.js', {
    parser: {jsx: true, syntax: "ecmascript"}
  })
})

test('parser options: should parse typescript', async () => {
  const code = `type Test = number; const t: Test = 5;`

  await extractMessages(code, 'test.js', {
    parser: {tsx: false, syntax: "typescript",}
  })

})

describe('extractMessagesFromFiles', () => {
  test('should extract from multiple files', async () => {
    const filePaths = [
      path.join(import.meta.dirname, 'fixtures/file1.js'),
      path.join(import.meta.dirname, 'fixtures/file2.tsx'),
      path.join(import.meta.dirname, 'fixtures/file3.ts'),
    ]

    const result = await extractMessagesFromFiles(filePaths, {
      parser: {tsx: true, syntax: "typescript"}
    })

    // Sort messages by id for deterministic results
    result.messages.sort((a, b) => a.id.localeCompare(b.id))

    result.messages.forEach((msg) => {
      msg.origin!.filename = path.relative(path.join(import.meta.dirname, 'fixtures'), msg.origin?.filename!)
    })

    expect(result.warnings).toHaveLength(0)
    expect(result.messages).toHaveLength(6)
    expect(result.messages).toMatchSnapshot()
  })

  test('should handle non-existent files gracefully', async () => {
    const filePaths = [
      path.join(import.meta.dirname, 'fixtures/file1.js'),
      path.join(import.meta.dirname, 'fixtures/non-existent.js'),
      path.join(import.meta.dirname, 'fixtures/file3.ts'),
    ]

    const result = await extractMessagesFromFiles(filePaths, {
      parser: {tsx: true, syntax: "typescript"}
    })

    // Sort messages by id for deterministic results
    result.messages.sort((a, b) => a.id.localeCompare(b.id))

    expect(result.warnings.length).toBeGreaterThan(0)
    expect(result.warnings.some(w => w.includes('non-existent.js'))).toBe(true)
    expect(result.messages.length).toBeGreaterThan(0) // Should still have messages from valid files
  })

  test('should handle empty array', async () => {
    const result = await extractMessagesFromFiles([])

    expect(result.messages).toHaveLength(0)
    expect(result.warnings).toHaveLength(0)
  })

  test('should work with different parser options', async () => {
    const filePaths = [
      path.join(import.meta.dirname, 'fixtures/file1.js'),
    ]

    const result = await extractMessagesFromFiles(filePaths, {
      parser: {syntax: "ecmascript"}
    })

    expect(result.messages.length).toBeGreaterThan(0)
    expect(result.warnings).toHaveLength(0)
  })

  test('messages should include origin with filename', async () => {
    const filePaths = [
      path.join(import.meta.dirname, 'fixtures/file1.js'),
      path.join(import.meta.dirname, 'fixtures/file3.ts'),
    ]

    const result = await extractMessagesFromFiles(filePaths, {
      parser: {syntax: "typescript"}
    })

    // Sort messages by id for deterministic results
    result.messages.sort((a, b) => a.id.localeCompare(b.id))

    expect(result.messages.length).toBeGreaterThan(0)

    // Check that all messages have origin with filename
    result.messages.forEach(msg => {
      expect(msg.origin).toBeDefined()
      expect(msg.origin?.filename).toBeDefined()
      expect(msg.origin?.filename).toMatch(/file[13]\.(js|ts)$/)
    })
  })
})

describe('createSwcExtractor', () => {
  const code = `
  import {t} from '@lingui/core/macro';
  import {t as customT} from '@my/macro';
  t\`From default package\`;
  customT\`From custom package\`;
  `

  async function extract(extractor: ExtractorType, linguiConfig: LinguiConfigNormalized) {
    const messages: ExtractedMessage[] = []
    await extractor.extract('test.js', code, (msg) => messages.push(msg), {linguiConfig})
    return messages.map((msg) => msg.message)
  }

  test('reads macro options from the Lingui config', async () => {
    const linguiConfig = makeConfig(
      {locales: ['en'], macro: {corePackage: ['@my/macro']}},
      {skipValidation: true},
    )

    expect(await extract(createSwcExtractor(), linguiConfig)).toEqual(['From custom package'])
  })

  test('explicit macro options take precedence over the Lingui config', async () => {
    const linguiConfig = makeConfig({locales: ['en']}, {skipValidation: true})

    const extractor = createSwcExtractor({macro: {corePackage: ['@my/macro']}})

    expect(await extract(extractor, linguiConfig)).toEqual(['From custom package'])
  })

  test('extracts with a jsxRuntime the native macro does not implement', async () => {
    // `@lingui/vue/config` sets `jsxRuntime: "vue"`
    const linguiConfig = makeConfig(
      {locales: ['en'], macro: {jsxRuntime: 'vue'} as LinguiConfigNormalized['macro']},
      {skipValidation: true},
    )

    expect(await extract(createSwcExtractor(), linguiConfig)).toEqual(['From default package'])
  })

  describe('source maps', () => {
    const linguiConfig = makeConfig({locales: ['en']}, {skipValidation: true})

    // Generated line 2 maps to line 10, column 2 (0-based: 9, 2) of App.vue
    const sourceMaps = {
      version: 3,
      sources: ['/project/src/App.vue'],
      names: [],
      mappings: 'AAAA;AASE',
    }

    const compiled = `import {t} from '@lingui/core/macro';\nt\`Hello\`;\n`

    async function extractOrigins(code: string, sourceMaps?: unknown) {
      const messages: ExtractedMessage[] = []
      await createSwcExtractor().extract('App.vue.js', code, (msg) => messages.push(msg), {
        linguiConfig,
        sourceMaps,
      })
      return messages.map((msg) => msg.origin)
    }

    test('maps origins through ctx.sourceMaps', async () => {
      expect(await extractOrigins(compiled)).toEqual([['App.vue.js', 2, 2]])
      expect(await extractOrigins(compiled, sourceMaps)).toEqual([['/project/src/App.vue', 10, 3]])
    })

    test('ctx.sourceMaps takes precedence over an inline source map', async () => {
      const inlineMap = {...sourceMaps, sources: ['/project/src/Other.vue']}
      const code =
        compiled +
        `//# sourceMappingURL=data:application/json;base64,${Buffer.from(JSON.stringify(inlineMap)).toString('base64')}\n`

      expect(await extractOrigins(code)).toEqual([['/project/src/Other.vue', 10, 3]])
      expect(await extractOrigins(code, sourceMaps)).toEqual([['/project/src/App.vue', 10, 3]])
    })
  })
})
