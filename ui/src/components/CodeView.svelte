<script lang="ts">
  import { go } from '@codemirror/lang-go';
  import { java } from '@codemirror/lang-java';
  import { defaultHighlightStyle, syntaxHighlighting } from '@codemirror/language';
  import { EditorState, type Extension } from '@codemirror/state';
  import { oneDarkHighlightStyle } from '@codemirror/theme-one-dark';
  import { Decoration, EditorView, lineNumbers } from '@codemirror/view';
  import { extOf } from '../lib/code';

  let {
    text,
    start,
    path,
    highlightLine = null,
    onLineClick,
  }: {
    text: string;
    start: number;
    path: string;
    highlightLine?: number | null;
    onLineClick?: (line: number) => void;
  } = $props();

  let host: HTMLDivElement;
  let dark = $state(window.matchMedia('(prefers-color-scheme: dark)').matches);

  $effect(() => {
    const mq = window.matchMedia('(prefers-color-scheme: dark)');
    const on = () => (dark = mq.matches);
    mq.addEventListener('change', on);
    return () => mq.removeEventListener('change', on);
  });

  /** Colours come from the page's CSS variables so the editor matches the rest of the window. */
  function theme(isDark: boolean): Extension {
    return EditorView.theme(
      {
        '&': { backgroundColor: 'transparent', color: 'var(--fg)' },
        '.cm-gutters': {
          backgroundColor: 'transparent',
          color: 'var(--fg-faint)',
          border: 'none',
        },
        '.cm-content': { caretColor: 'transparent' },
        '&.cm-focused': { outline: 'none' },
      },
      { dark: isDark },
    );
  }

  function language(): Extension[] {
    switch (extOf(path)) {
      case 'java':
        return [java()];
      case 'go':
        return [go()];
      default:
        return [];
    }
  }

  $effect(() => {
    const doc = text;
    const first = start;
    const mark = highlightLine;
    const decorations: Extension[] = [];
    if (mark !== null && mark >= first) {
      const n = mark - first + 1;
      const state = EditorState.create({ doc });
      if (n <= state.doc.lines) {
        const from = state.doc.line(n).from;
        decorations.push(
          EditorView.decorations.of(Decoration.set([Decoration.line({ class: 'call-line' }).range(from)])),
        );
      }
    }
    const view = new EditorView({
      parent: host,
      state: EditorState.create({
        doc,
        extensions: [
          EditorState.readOnly.of(true),
          EditorView.editable.of(false),
          lineNumbers({ formatNumber: (n) => String(n + first - 1) }),
          ...language(),
          theme(dark),
          syntaxHighlighting(dark ? oneDarkHighlightStyle : defaultHighlightStyle),
          ...decorations,
          EditorView.domEventHandlers({
            click(e, v) {
              const pos = v.posAtCoords({ x: e.clientX, y: e.clientY });
              if (pos !== null) onLineClick?.(v.state.doc.lineAt(pos).number + first - 1);
            },
          }),
        ],
      }),
    });
    return () => view.destroy();
  });
</script>

<div class="cm-host" bind:this={host}></div>
