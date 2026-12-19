import { Highlight, themes } from 'prism-react-renderer'
import ReactMarkdown, { type Components } from 'react-markdown'
import remarkGfm from 'remark-gfm'
import { useLanguage } from '@/lib/highlightLanguages'
import { remarkBreaks } from '@/lib/remarkBreaks'
import { useTheme } from '@/lib/theme'

function CodeBlock({ tag, code }: { tag: string; code: string }) {
  const language = useLanguage(tag)
  const theme = useTheme()
  if (!language) return <code className="block font-mono text-xs">{code}</code>
  return (
    <Highlight code={code} language={language} theme={theme === 'dark' ? themes.vsDark : themes.vsLight}>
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
    return <code className="rounded bg-muted px-1 font-mono text-xs">{children}</code>
  },
  pre: ({ children }) => (
    <pre className="overflow-x-auto whitespace-pre-wrap break-words rounded bg-muted p-2 font-mono text-xs text-foreground">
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
    <div className="prose prose-sm max-w-none break-words dark:prose-invert">
      <ReactMarkdown remarkPlugins={breaks ? [remarkGfm, remarkBreaks] : [remarkGfm]} components={components}>
        {text}
      </ReactMarkdown>
    </div>
  )
}
