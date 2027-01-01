// Finds on-screen text written directly in a screen. Used by screen-text.test.mjs only.
import ts from 'typescript'

const ATTRIBUTES = new Set(['title', 'aria-label', 'aria-description', 'placeholder', 'alt', 'label', 'summary', 'legend', 'hint'])
// Names of products, file formats and sample values that are the same in every language.
const SAME = /^(GameLobbies|LobbiesUI|Steam|SteamGridDB|IGDB|GOG|Epic Games|Backloggd|RetroAchievements|Wikipedia|Wikimedia|PCGamingWiki|Ludusavi|GitHub|Discord|Twitch|Xbox|PlayStation|Nintendo|Battle\.net|Ubisoft Connect|EA app|Ctrl|Shift|Alt|Esc|Enter|Tab|Del|F\d+|[A-Z]:\\.*|https?:\S*|[\w-]+\.(exe|json|sqlite|zip|md))$/
const WORDS = /[A-Za-z]{2,}/

export function directText(name, source) {
  const file = ts.createSourceFile(name, source, ts.ScriptTarget.Latest, true, name.endsWith('x') ? ts.ScriptKind.TSX : ts.ScriptKind.TS)
  const found = []
  const add = (node, text) => {
    const line = file.getLineAndCharacterOfPosition(node.getStart()).line + 1
    if (!source.split('\n')[line - 1].includes('i18n-same')) found.push(name + ':' + line + ' ' + JSON.stringify(text.trim().slice(0, 60)))
  }
  const visit = node => {
    if (ts.isImportDeclaration(node) || ts.isTypeNode(node)) return
    if (ts.isJsxText(node)) { if (WORDS.test(node.text) && !SAME.test(node.text.trim())) add(node, node.text) }
    else if (ts.isStringLiteralLike(node) || ts.isTemplateHead(node) || ts.isTemplateMiddleOrTemplateTail(node)) {
      const text = node.text.trim(), parent = node.parent
      const shownAttribute = ts.isJsxAttribute(parent) && ATTRIBUTES.has(parent.name.getText())
      // A sentence or capitalized word; class names, keys and commands are lower case or have no spaces.
      const sentence = /^[A-Z][a-z’']+([ .,!?:…]|$)/.test(text) || /[a-z] [a-z]/.test(text) && /[A-Z.,!?’…]/.test(text)
      const key = ts.isPropertyAssignment(parent) && parent.name === node || ts.isBinaryExpression(parent) && /^[!=]==?$/.test(parent.operatorToken.getText()) || ts.isCaseClause(parent)
      if (WORDS.test(text) && !SAME.test(text) && !key && (shownAttribute || sentence)) add(node, text)
    }
    ts.forEachChild(node, visit)
  }
  visit(file)
  return found
}

export function usedKeys(source) {
  return [...source.matchAll(/\b(?:t|pieces)\(\s*'([\w.]+)'|<T\s+id="([\w.]+)"/g)].map(found => found[1] ?? found[2])
}
