import { TableKit } from '@tiptap/extension-table'
import { EditorContent, useEditor, type Editor } from '@tiptap/react'
import StarterKit from '@tiptap/starter-kit'
import clsx from 'clsx'
import { Bold, Code, Code2, Heading1, Heading2, Heading3, Italic, Link2, List, ListOrdered, Minus, Pilcrow, Quote, Redo2, Strikethrough, Table2, Underline, Undo2 } from 'lucide-react'
import { useEffect, useRef, useState, type ReactNode } from 'react'

/** The editor, shared by the web page and the iOS app's embedded editor. `plain` limits it to what a .txt can hold. */
export function useDocEditor({ html, plain, editable, onChange }: { html: string; plain: boolean; editable: boolean; onChange?: () => void }) {
  const cb = useRef(onChange)
  cb.current = onChange
  return useEditor({
    extensions: plain
      ? [StarterKit.configure({ heading: false, bold: false, italic: false, strike: false, underline: false, code: false, codeBlock: false, blockquote: false, bulletList: false, orderedList: false, listItem: false, listKeymap: false, horizontalRule: false, link: false })]
      : [StarterKit.configure({ heading: { levels: [1, 2, 3] }, link: { openOnClick: false, autolink: true, HTMLAttributes: { rel: 'noopener noreferrer nofollow', target: '_blank' } } }), TableKit.configure({ table: { resizable: false } })],
    content: html,
    editable,
    editorProps: { attributes: { class: 'doc-prose', 'aria-label': 'Document', spellcheck: 'true' } },
    onUpdate: () => cb.current?.(),
  }, [html, plain])
}

function Btn({ label, active, disabled, onClick, children }: { label: string; active?: boolean; disabled?: boolean; onClick: () => void; children: ReactNode }) {
  return (
    <button type="button" aria-label={label} title={label} aria-pressed={active} disabled={disabled} onMouseDown={(e) => e.preventDefault()} onClick={onClick}
      className={clsx('inline-flex h-9 w-9 shrink-0 items-center justify-center rounded-lg text-fg-2 hover:bg-surface-2 disabled:opacity-35 coarse:h-10 coarse:w-10', active && 'bg-primary-soft text-primary-ink hover:bg-primary-soft')}>{children}</button>
  )
}
const Sep = () => <span className="mx-1 h-5 w-px shrink-0 bg-line" aria-hidden />
const Txt = ({ label, onClick, danger }: { label: string; onClick: () => void; danger?: boolean }) => (
  <button type="button" className={clsx('h-8 shrink-0 rounded-lg px-2 text-xs font-medium hover:bg-surface-2', danger ? 'text-danger' : 'text-fg-2')} onMouseDown={(e) => e.preventDefault()} onClick={onClick}>{label}</button>
)

export function EditorToolbar({ editor, plain }: { editor: Editor | null; plain: boolean }) {
  const [link, setLink] = useState<string | null>(null)
  const [, force] = useState(0)
  useEffect(() => {
    if (!editor) return
    const f = () => force((n) => n + 1)
    editor.on('transaction', f)
    return () => { editor.off('transaction', f) }
  }, [editor])
  if (!editor) return null
  const c = () => editor.chain().focus()
  const can = editor.isEditable
  const i = 'h-[18px] w-[18px]'
  const openLink = () => setLink(editor.getAttributes('link').href ?? 'https://')
  const applyLink = (url: string) => {
    const u = url.trim()
    if (!u || u === 'https://') c().extendMarkRange('link').unsetLink().run()
    else c().extendMarkRange('link').setLink({ href: /^[a-z][a-z0-9+.-]*:/i.test(u) || u.startsWith('/') || u.startsWith('#') ? u : `https://${u}` }).run()
    setLink(null)
  }
  return (
    <div className="border-b border-line bg-surface">
    {/* one scrollable row on a phone, wrapping on wider screens */}
    <div role="toolbar" aria-label="Formatting" className="flex items-center gap-0.5 overflow-x-auto px-2 py-1.5 [scrollbar-width:none] sm:flex-wrap sm:overflow-visible sm:px-3 [&::-webkit-scrollbar]:hidden">
      <Btn label="Undo" disabled={!can || !editor.can().undo()} onClick={() => c().undo().run()}><Undo2 className={i} /></Btn>
      <Btn label="Redo" disabled={!can || !editor.can().redo()} onClick={() => c().redo().run()}><Redo2 className={i} /></Btn>
      {!plain && (<>
        <Sep />
        <Btn label="Paragraph" disabled={!can} active={editor.isActive('paragraph') && !editor.isActive('bulletList') && !editor.isActive('orderedList')} onClick={() => c().setParagraph().run()}><Pilcrow className={i} /></Btn>
        <Btn label="Heading 1" disabled={!can} active={editor.isActive('heading', { level: 1 })} onClick={() => c().toggleHeading({ level: 1 }).run()}><Heading1 className={i} /></Btn>
        <Btn label="Heading 2" disabled={!can} active={editor.isActive('heading', { level: 2 })} onClick={() => c().toggleHeading({ level: 2 }).run()}><Heading2 className={i} /></Btn>
        <Btn label="Heading 3" disabled={!can} active={editor.isActive('heading', { level: 3 })} onClick={() => c().toggleHeading({ level: 3 }).run()}><Heading3 className={i} /></Btn>
        <Sep />
        <Btn label="Bold (⌘B)" disabled={!can} active={editor.isActive('bold')} onClick={() => c().toggleBold().run()}><Bold className={i} /></Btn>
        <Btn label="Italic (⌘I)" disabled={!can} active={editor.isActive('italic')} onClick={() => c().toggleItalic().run()}><Italic className={i} /></Btn>
        <Btn label="Underline (⌘U)" disabled={!can} active={editor.isActive('underline')} onClick={() => c().toggleUnderline().run()}><Underline className={i} /></Btn>
        <Btn label="Strikethrough" disabled={!can} active={editor.isActive('strike')} onClick={() => c().toggleStrike().run()}><Strikethrough className={i} /></Btn>
        <Btn label="Inline code" disabled={!can} active={editor.isActive('code')} onClick={() => c().toggleCode().run()}><Code className={i} /></Btn>
        <Btn label="Link" disabled={!can} active={editor.isActive('link')} onClick={openLink}><Link2 className={i} /></Btn>
        <Sep />
        <Btn label="Bulleted list" disabled={!can} active={editor.isActive('bulletList')} onClick={() => c().toggleBulletList().run()}><List className={i} /></Btn>
        <Btn label="Numbered list" disabled={!can} active={editor.isActive('orderedList')} onClick={() => c().toggleOrderedList().run()}><ListOrdered className={i} /></Btn>
        <Btn label="Quote" disabled={!can} active={editor.isActive('blockquote')} onClick={() => c().toggleBlockquote().run()}><Quote className={i} /></Btn>
        <Btn label="Code block" disabled={!can} active={editor.isActive('codeBlock')} onClick={() => c().toggleCodeBlock().run()}><Code2 className={i} /></Btn>
        <Btn label="Table" disabled={!can || editor.isActive('table')} onClick={() => c().insertTable({ rows: 3, cols: 3, withHeaderRow: false }).run()}><Table2 className={i} /></Btn>
        <Btn label="Divider" disabled={!can} onClick={() => c().setHorizontalRule().run()}><Minus className={i} /></Btn>
        {editor.isActive('table') && can && (<>
          <Sep />
          <Txt label="+ Row" onClick={() => c().addRowAfter().run()} />
          <Txt label="+ Column" onClick={() => c().addColumnAfter().run()} />
          <Txt label="− Row" onClick={() => c().deleteRow().run()} />
          <Txt label="− Column" onClick={() => c().deleteColumn().run()} />
          <Txt label="Delete table" danger onClick={() => c().deleteTable().run()} />
        </>)}
      </>)}
    </div>
      {link !== null && (
        <form className="flex w-full items-center gap-2 px-2 pb-2 sm:px-3" onSubmit={(e) => { e.preventDefault(); applyLink(link) }}>
          <input autoFocus aria-label="Link address" value={link} onChange={(e) => setLink(e.target.value)} placeholder="https://example.com" className="h-9 min-w-0 flex-1 rounded-lg border border-line-strong bg-bg px-3 text-sm outline-none focus:border-primary" />
          <button type="submit" className="h-9 rounded-lg bg-primary px-3 text-sm font-medium text-primary-fg">Apply</button>
          {editor.isActive('link') && <button type="button" onClick={() => { c().extendMarkRange('link').unsetLink().run(); setLink(null) }} className="h-9 rounded-lg px-3 text-sm text-fg-2 hover:bg-surface-2">Remove</button>}
          <button type="button" onClick={() => setLink(null)} className="h-9 rounded-lg px-3 text-sm text-fg-2 hover:bg-surface-2">Cancel</button>
        </form>
      )}
    </div>
  )
}

export function DocSurface({ editor }: { editor: Editor | null }) {
  return (
    <div className="min-h-0 flex-1 overflow-y-auto bg-bg" onClick={() => editor?.chain().focus().run()}>
      <div className="mx-auto my-0 min-h-full max-w-[820px] bg-surface px-5 py-8 sm:my-6 sm:min-h-[calc(100%-3rem)] sm:rounded-xl sm:border sm:border-line sm:px-14 sm:py-12" onClick={(e) => e.stopPropagation()}>
        <EditorContent editor={editor} />
      </div>
    </div>
  )
}
