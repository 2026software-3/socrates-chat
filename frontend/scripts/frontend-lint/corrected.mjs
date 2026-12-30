// 被審查糾正過的前端寫法；每條的來源 PR 寫在訊息結尾。
const GREEK = /[\u0370-\u03FF\u1F00-\u1FFF]/

const elementName = (opening) => (opening.name.type === 'JSXIdentifier' ? opening.name.name : undefined)

function attribute(opening, name) {
  return opening.attributes.find((a) => a.type === 'JSXAttribute' && a.name.name === name)
}

/** 屬性是固定字串時回傳它；`x`、`{'x'}` 與 `` {`x`} `` 都算。 */
function literal(attr) {
  const value = attr?.value?.type === 'JSXExpressionContainer' ? attr.value.expression : attr?.value
  if (value?.type === 'Literal') return value.value
  if (value?.type === 'TemplateLiteral' && value.expressions.length === 0) return value.quasis[0].value.cooked
  return undefined
}

function propertyName(member) {
  if (member?.type !== 'MemberExpression') return undefined
  return member.computed ? member.property.value : member.property.name
}

/** 按鈕在表單裡的預設 type 是 submit，沒寫明就會誤送表單。 */
function buttonType(context) {
  const buttons = new Set(['button'])
  return {
    ImportDeclaration(node) {
      if (node.source.value !== '@/components/ui/button') return
      for (const specifier of node.specifiers) {
        if (specifier.type === 'ImportSpecifier' && specifier.imported.name === 'Button') buttons.add(specifier.local.name)
      }
    },
    JSXOpeningElement(node) {
      if (!buttons.has(elementName(node)) || attribute(node, 'type') || attribute(node, 'asChild')) return
      if (node.attributes.some((a) => a.type === 'JSXSpreadAttribute')) return
      context.report({ node, message: 'Write type="button", or type="submit" when the button submits its form; the default is submit. (#1136)' })
    },
  }
}

function nativeFileInput(context) {
  return {
    JSXOpeningElement(node) {
      if (literal(attribute(node, 'type')) !== 'file') return
      const className = attribute(node, 'className')
      if (elementName(node) === 'input' && className && /\bsr-only\b/.test(context.sourceCode.getText(className))) return
      context.report({
        node,
        message: 'The browser labels its own file button in the browser language. Use <input type="file" className="sr-only"> and open it from a translated button, as roster-page.tsx does. (#1024)',
      })
    },
  }
}

function noInnerHtml(context) {
  const message = 'Build the DOM with JSX, textContent or DOMParser; HTML made from strings can run injected scripts. (#1136)'
  return {
    AssignmentExpression(node) {
      if (['innerHTML', 'outerHTML'].includes(propertyName(node.left))) context.report({ node, message })
    },
    CallExpression(node) {
      if (propertyName(node.callee) === 'insertAdjacentHTML') context.report({ node, message })
    },
    JSXAttribute(node) {
      if (node.name.name === 'dangerouslySetInnerHTML') context.report({ node, message })
    },
  }
}

function screenshotHelper(context) {
  return {
    CallExpression(node) {
      if (propertyName(node.callee) !== 'toHaveScreenshot') return
      context.report({
        node,
        message: 'Use expectScreenshot from tests/e2e/fixtures.ts; it waits for fonts and select text to settle, so the picture is the same on every run. (#1132, #1170)',
      })
    },
  }
}

const isFunction = (node) => /Function/.test(node.type)

function enclosingFunction(node) {
  let parent = node.parent
  while (parent && !isFunction(parent)) parent = parent.parent
  return parent
}

const isCopy = (node) => {
  const name = node.callee.type === 'Identifier' ? node.callee.name : propertyName(node.callee)
  return name === 'copyToClipboard' || (name === 'writeText' && node.callee.type === 'MemberExpression')
}

/** 「已複製」要等寫入成功：放在成功的 callback，或 await 之後。 */
function copiedAfterWrite(context) {
  const copies = []
  const setters = []
  return {
    CallExpression(node) {
      if (isCopy(node)) copies.push(node)
      const [value] = node.arguments
      const clears = value?.type === 'Literal' && !value.value
      if (node.callee.type === 'Identifier' && /^set\w*Copied/.test(node.callee.name) && value && !clears) setters.push(node)
    },
    'Program:exit'() {
      for (const setter of setters) {
        const scope = enclosingFunction(setter)
        const early = copies.some(
          (copy) =>
            enclosingFunction(copy) === scope && (copy.parent.type !== 'AwaitExpression' || copy.range[0] > setter.range[0]),
        )
        if (early) {
          context.report({
            node: setter,
            message: 'Show "copied" only after the clipboard write succeeds: pass it as the onCopied callback of copyToClipboard. (#890)',
          })
        }
      }
    },
  }
}

function isHidden(node) {
  for (let parent = node; parent; parent = parent.parent) {
    if (parent.type !== 'JSXElement') continue
    const hidden = attribute(parent.openingElement, 'aria-hidden')
    if (hidden && (hidden.value === null || String(literal(hidden) ?? hidden.value.expression?.value) === 'true')) return true
  }
  return false
}

/** 希臘文是裝飾：螢幕報讀軟體會逐字念出來，所以一律 aria-hidden。 */
function greekDecoration(context) {
  const message = 'Greek text is decoration: put aria-hidden="true" on this element, and give screen readers the translated text. (#1144)'
  return {
    JSXOpeningElement(node) {
      const className = attribute(node, 'className')
      if (className && /\b[\w-]*greek\b/.test(context.sourceCode.getText(className)) && !isHidden(node.parent)) {
        context.report({ node, message })
      }
      const label = attribute(node, 'aria-label')
      if (label && GREEK.test(context.sourceCode.getText(label))) context.report({ node: label, message })
    },
    JSXText(node) {
      const inComponent = node.parent.type === 'JSXElement' && /^[A-Z]/.test(elementName(node.parent.openingElement) ?? '')
      if (GREEK.test(node.value) && !inComponent && !isHidden(node.parent)) context.report({ node, message })
    },
  }
}

/** 操作結果只有一種通知；另一套會同時出現在畫面上，樣式和規則也不同。 */
function sharedToast(context) {
  const check = (source) => {
    if (source?.value !== 'sonner') return
    context.report({
      node: source,
      message: "Show results with useToast from '@/components/vedute/toast-context'; sonner was removed so every notice looks and behaves the same (DESIGN.md, Toast).",
    })
  }
  return {
    ImportDeclaration: (node) => check(node.source),
    ExportNamedDeclaration: (node) => check(node.source),
    ExportAllDeclaration: (node) => check(node.source),
    ImportExpression: (node) => check(node.source),
  }
}

export const corrected = {
  'button-type': { create: buttonType },
  'native-file-input': { create: nativeFileInput },
  'no-inner-html': { create: noInnerHtml },
  'screenshot-helper': { create: screenshotHelper },
  'copied-after-write': { create: copiedAfterWrite },
  'greek-decoration': { create: greekDecoration },
  'shared-toast': { create: sharedToast },
}
