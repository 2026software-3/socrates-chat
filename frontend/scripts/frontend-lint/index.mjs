import { readFileSync } from 'node:fs'
import { posix, relative, sep } from 'node:path'
import { fileURLToPath } from 'node:url'
import { corrected } from './corrected.mjs'

const legacy = JSON.parse(readFileSync(new URL('./legacy.json', import.meta.url), 'utf8'))
const frontend = fileURLToPath(new URL('../../', import.meta.url))
const layers = ['app', 'features', 'components/vedute', 'components/ui', 'lib']
const globals = new Set(['window', 'globalThis', 'self'])

function layer(file) {
  return layers.findIndex((name) => file.startsWith(`src/${name}/`) || file === `src/${name}`)
}

function sourceFile(context) {
  return relative(frontend, context.filename).split(sep).join('/')
}

function importTarget(file, value) {
  if (typeof value !== 'string') return undefined
  if (value.startsWith('@/')) return posix.normalize(`src/${value.slice(2)}`)
  if (value.startsWith('.')) return posix.join(posix.dirname(file), value)
  return undefined
}

const runtimeKeys = new Set(['useEffect-import', 'useEffect-use', 'useEffect-member', 'setTimeout'])

function reporter(context, owns) {
  const allowed = legacy[sourceFile(context)] ?? {}
  const seen = new Map()
  const report = (node, key, message) => {
    const count = (seen.get(key) ?? 0) + 1
    seen.set(key, count)
    if (count > (allowed[key] ?? 0)) context.report({ node, message: `${message} [${key}]` })
  }
  // Legacy entries may only shrink: an allowance above the actual count must be lowered.
  report.finish = (node) => {
    for (const [key, limit] of Object.entries(allowed)) {
      const actual = seen.get(key) ?? 0
      if (owns(key) && actual < limit) {
        context.report({
          node,
          message: `scripts/frontend-lint/legacy.json allows ${limit} for ${key} but the file has ${actual}. Lower the entry to ${actual}${actual === 0 ? ' (remove it)' : ''}.`,
        })
      }
    }
  }
  return report
}

function architecture(context) {
  const file = sourceFile(context)
  const from = layer(file)
  const report = reporter(context, (key) => !runtimeKeys.has(key))

  function check(source) {
    const target = importTarget(file, source?.value)
    if (!target) return
    const to = layer(target)
    if (from === 1 && to === 3) {
      report(source, target, `Use components/vedute for UI (imported ${target}). Add a Vedute component when needed.`)
    } else if (from === 1 && to === 1 && file.split('/')[2] !== target.split('/')[2]) {
      report(source, target, `Avoid depending on ${target}; compose the features in src/app or move shared logic to src/lib.`)
    } else if (to !== -1 && to < from) {
      report(source, target, `Move shared code out of ${target} to its owning lower layer, or pass it from the caller.`)
    }
  }

  return {
    ImportDeclaration: (node) => check(node.source),
    ExportNamedDeclaration: (node) => check(node.source),
    ExportAllDeclaration: (node) => check(node.source),
    ImportExpression: (node) => check(node.source),
    TSImportType: (node) => check(node.argument?.literal ?? node.source),
    TSExternalModuleReference: (node) => check(node.expression),
    CallExpression: (node) => {
      if (node.callee.type === 'Identifier' && node.callee.name === 'require') check(node.arguments[0])
    },
    'Program:exit': (node) => report.finish(node),
  }
}

const effectMessage = 'Use useServerResource for data reads, usePolling for polling, or put reusable external synchronization in a hook under src/lib.'
const timerMessage = 'Use useInterval or usePolling from src/lib for repeated work. Put reusable one-shot scheduling in src/lib.'

function propertyName(node) {
  if (node.computed) return node.property.value
  return node.property.name
}

function featureRuntime(context) {
  const report = reporter(context, (key) => runtimeKeys.has(key))
  const react = new Set(['React'])

  return {
    ImportDeclaration(node) {
      if (node.source.value !== 'react') return
      for (const specifier of node.specifiers) {
        if (specifier.type === 'ImportSpecifier' && specifier.imported.name === 'useEffect') {
          report(specifier, 'useEffect-import', effectMessage)
          const binding = context.sourceCode.getDeclaredVariables(node).find((variable) => variable.name === specifier.local.name)
          for (const reference of binding?.references ?? []) report(reference.identifier, 'useEffect-use', effectMessage)
        }
        if (specifier.type === 'ImportNamespaceSpecifier' || specifier.type === 'ImportDefaultSpecifier') {
          react.add(specifier.local.name)
        }
      }
    },
    'Program:exit'(node) {
      for (const reference of context.sourceCode.getScope(node).through) {
        if (reference.identifier.name === 'setTimeout') {
          report(reference.identifier, 'setTimeout', timerMessage)
        }
      }
      report.finish(node)
    },
    MemberExpression(node) {
      if (node.object.type !== 'Identifier') return
      const name = propertyName(node)
      if (globals.has(node.object.name) && name === 'setTimeout') {
        report(node, 'setTimeout', timerMessage)
      }
      if (react.has(node.object.name) && name === 'useEffect') {
        report(node, 'useEffect-member', effectMessage)
      }
      if (globals.has(node.object.name) && name === 'fetch') {
        context.report({ node, message: 'Use src/lib/api to send requests.' })
      }
    },
  }
}

export default {
  meta: { name: 'frontend' },
  rules: {
    'import-boundaries': { create: architecture },
    'feature-runtime': { create: featureRuntime },
    ...corrected,
  },
}
