// Gemini が Web 検索で使った参照元の表示。HTML は Rust 側 (manage/web.rs) の references_html が作る。

/**
 * Google の検索候補を表示する。そのまま表示することが求められており、独自の CSS を含むため、
 * アプリ側のスタイルと干渉しないよう Shadow DOM に展開する。スクリプトは CSP で実行されない。
 */
export function mountSearchSuggestions(root: ParentNode): void {
  root.querySelectorAll<HTMLElement>(".search-suggestions[data-html]").forEach((host) => {
    if (host.shadowRoot) return;
    host.attachShadow({ mode: "open" }).innerHTML = host.dataset.html ?? "";
  });
}

/** クリックされたリンク。Shadow DOM 内のリンクは event.target では取れないため経路から探す。 */
export function clickedLink(event: Event): HTMLAnchorElement | null {
  const link = event.composedPath().find((node) => node instanceof HTMLAnchorElement);
  return (link as HTMLAnchorElement | undefined) ?? null;
}
