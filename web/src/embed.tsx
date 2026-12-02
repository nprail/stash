import '@fontsource-variable/inter'
import './index.css'
import { useEffect, useState } from 'react'
import { createRoot } from 'react-dom/client'
import { DocSurface, EditorToolbar, useDocEditor } from '@/features/editor/DocEditor'

/**
 * The editor as a bare page, for native apps to host in a web view. The app does all the talking to the server
 * (so this page needs no sign-in): it calls `stashEditor.load(...)` with the document, reads it back with
 * `stashEditor.getHTML()`, and hears about edits through the `stash` message handler.
 */
interface Api { load: (html: string, plain: boolean, editable: boolean) => void; getHTML: () => string; focus: () => void }
declare global { interface Window { stashEditor: Api; webkit?: { messageHandlers?: { stash?: { postMessage: (m: unknown) => void } } } } }

const post = (m: unknown) => window.webkit?.messageHandlers?.stash?.postMessage(m)
type Doc = { html: string; plain: boolean; editable: boolean }
let push: ((d: Doc) => void) | null = null
let pending: Doc | null = null
let current = () => ''
let focus = () => {}
window.stashEditor = { load: (html, plain, editable) => { const d = { html, plain, editable }; if (push) push(d); else pending = d }, getHTML: () => current(), focus: () => focus() }

function App() {
  const [doc, setDoc] = useState<Doc>(pending ?? { html: '', plain: false, editable: false })
  useEffect(() => { push = setDoc; pending = null; post({ type: 'ready' }); return () => { push = null } }, [])
  const editor = useDocEditor({ ...doc, onChange: () => post({ type: 'change' }) })
  useEffect(() => { current = () => editor?.getHTML() ?? ''; focus = () => editor?.commands.focus('end') }, [editor])
  return (
    <div className="flex h-[100dvh] flex-col bg-surface">
      {doc.editable && <EditorToolbar editor={editor} plain={doc.plain} />}
      <DocSurface editor={editor} />
    </div>
  )
}

createRoot(document.getElementById('root')!).render(<App />)
