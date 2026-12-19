import { Highlight, type PrismTheme } from 'prism-react-renderer'
import ReactMarkdown, { type Components } from 'react-markdown'
import remarkGfm from 'remark-gfm'
import { useLanguage } from '@/lib/highlightLanguages'
import { remarkBreaks } from '@/lib/remarkBreaks'

/** Both themes: the variables change with them. */
const CODE: PrismTheme = {
  plain: { color: 'var(--foreground)' },
  styles: [
    { types: ['comment', 'prolog', 'cdata'], style: { color: 'var(--hint-fg)', fontStyle: 'italic' } },
    { types: ['keyword', 'tag', 'atrule', 'selector', 'important'], style: { color: 'var(--accent-ink)', fontWeight: '600' } },
    { types: ['string', 'char', 'attr-value', 'inserted'], style: { color: 'var(--status-idle)' } },
    { types: ['number', 'boolean', 'constant', 'symbol'], style: { color: 'var(--status-working)' } },
    { types: ['function', 'class-name', 'attr-name', 'property'], style: { color: 'var(--status-created)' } },
    { types: ['deleted'], style: { color: 'var(--status-blocked)' } },
  ],
}

function CodeBlock({ tag, code }: { tag: string; code: string }) {
  const language = useLanguage(tag)
  if (!language) return <code className="block font-mono text-xs">{code}</code>
  return (
    <Highlight code={code} language={language} theme={CODE}>
      {({ tokens, getLineProps, getTokenProps }) => (
        <code className="block font-mono text-xs">
          {tokens.map((line, i) => (
            <div key={i} {...getLineProps({ line })}>
              {line.map((token, key) => (
                <span key={key} {...getTokenProps({ token })} />
              ))}
            </div>
          ))}
        </code>
      )}
    </Highlight>
  )
}

const components: Components = {
  code({ className, children }) {
    const tag = className?.match(/language-(\S+)/)?.[1]
    if (tag) return <CodeBlock tag={tag} code={String(children ?? '').replace(/\n$/, '')} />
    return <code className="rounded-sm bg-raised px-1 font-mono text-xs">{children}</code>
  },
  pre: ({ children }) => (
    <pre className="overflow-x-auto whitespace-pre-wrap break-words rounded-sm bg-raised p-2 font-mono text-xs text-foreground">
      {children}
    </pre>
  ),
  table: ({ children }) => (
    <div className="overflow-x-auto">
      <table>{children}</table>
    </div>
  ),
  a: ({ children, href }) => (
    <a href={href} target="_blank" rel="noopener noreferrer">
      {children}
    </a>
  ),
  // What an agent writes must not make the browser fetch from elsewhere.
  img: ({ alt }) => <span>[image: {alt}]</span>,
}

/** `breaks`: a person's single newline is a line break. */
export function Markdown({ text, breaks = false }: { text: string; breaks?: boolean }) {
  return (
    <div className="prose prose-sm max-w-none break-words">
      <ReactMarkdown remarkPlugins={breaks ? [remarkGfm, remarkBreaks] : [remarkGfm]} components={components}>
        {text}
      </ReactMarkdown>
    </div>
  )
}
