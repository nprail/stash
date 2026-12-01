import type { Config } from 'tailwindcss'

const v = (name: string) => `rgb(var(--${name}) / <alpha-value>)`

export default {
  darkMode: 'class',
  content: ['./index.html', './src/**/*.{ts,tsx}'],
  theme: {
    screens: { sm: '640px', md: '768px', lg: '1024px', xl: '1280px', '2xl': '1536px', coarse: { raw: '(pointer: coarse)' }, short: { raw: '(max-height: 520px)' } },
    extend: {
      fontFamily: { sans: ['"Inter Variable"', 'Inter', 'system-ui', 'sans-serif'], mono: ['ui-monospace', 'SFMono-Regular', 'Menlo', 'monospace'] },
      colors: {
        bg: v('bg'), surface: v('surface'), 'surface-2': v('surface-2'), line: v('line'), 'line-strong': v('line-strong'),
        fg: v('fg'), 'fg-2': v('fg-2'), muted: v('muted'),
        primary: v('primary'), 'primary-fg': v('primary-fg'), 'primary-soft': v('primary-soft'), 'primary-ink': v('primary-ink'), 'primary-line': v('primary-line'),
        teal: v('teal'), danger: v('danger'), 'danger-soft': v('danger-soft'), ok: v('ok'), 'ok-soft': v('ok-soft'), warn: v('warn'), 'warn-soft': v('warn-soft'),
        mark: v('mark'),
      },
      borderRadius: { xl: '12px' },
      boxShadow: { pop: '0 8px 24px rgba(0,0,0,.18)' },
      keyframes: { in: { from: { opacity: '0', transform: 'translateY(4px)' }, to: { opacity: '1', transform: 'none' } } },
      animation: { in: 'in .12s ease-out' },
    },
  },
  plugins: [],
} satisfies Config
