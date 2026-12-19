interface Node {
  type: string
  value?: string
  children?: Node[]
}

function breakText(node: Node): void {
  if (!node.children) return
  const out: Node[] = []
  for (const child of node.children) {
    if (child.type === 'text' && child.value?.includes('\n')) {
      child.value.split(/[ \t]*\r?\n[ \t]*/).forEach((part, i) => {
        if (i > 0) out.push({ type: 'break' })
        if (part !== '') out.push({ type: 'text', value: part })
      })
    } else {
      breakText(child)
      out.push(child)
    }
  }
  node.children = out
}

/** A remark plugin: a single newline in prose becomes a line break. Code is left alone. */
export function remarkBreaks() {
  return (tree: Node) => breakText(tree)
}
