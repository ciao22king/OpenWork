// Hand-drawn 24px line icons. Every icon shares the same stroke, caps and join.
const PATHS: Record<string, string> = {
  bolt: '<path d="M13 2.5 4.8 13.2h6.1L9.8 21.5 18.4 10.6h-6.2L13 2.5Z"/>',
  box:
    '<path d="M21 16V8a1.8 1.8 0 0 0-.9-1.56l-7-4a1.8 1.8 0 0 0-1.8 0l-7 4A1.8 1.8 0 0 0 3 8v8a1.8 1.8 0 0 0 .9 1.56l7 4a1.8 1.8 0 0 0 1.8 0l7-4A1.8 1.8 0 0 0 21 16Z"/><path d="m3.3 7.1 8.7 5 8.7-5"/><path d="M12 22V12"/>',
  history:
    '<path d="M3.5 12a8.5 8.5 0 1 0 2.6-6.1"/><path d="M3 4.5v4h4"/><path d="M12 7.8v4.7l3.1 1.9"/>',
  sliders:
    '<path d="M4 6h9"/><path d="M17 6h3"/><circle cx="15" cy="6" r="2"/><path d="M4 12h3"/><path d="M11 12h9"/><circle cx="9" cy="12" r="2"/><path d="M4 18h9"/><path d="M17 18h3"/><circle cx="15" cy="18" r="2"/>',
  folder:
    '<path d="M3.5 7.5A2.5 2.5 0 0 1 6 5h3.4a2 2 0 0 1 1.6.8l.9 1.2H18a2.5 2.5 0 0 1 2.5 2.5v6.8A2.5 2.5 0 0 1 18 18.8H6a2.5 2.5 0 0 1-2.5-2.5V7.5Z"/>',
  check: '<path d="m4.5 12.6 4.7 4.7 10.3-10.6"/>',
  x: '<path d="M6 6l12 12"/><path d="M18 6 6 18"/>',
  alert:
    '<path d="M10.3 3.9 2.4 17.6A2 2 0 0 0 4.1 20.6h15.8a2 2 0 0 0 1.7-3L13.7 3.9a2 2 0 0 0-3.4 0Z"/><path d="M12 9v4.5"/><path d="M12 17h.01"/>',
  install:
    '<path d="M12 3.5v11"/><path d="m7.5 10.5 4.5 4.5 4.5-4.5"/><path d="M4 17.5v1.8A1.7 1.7 0 0 0 5.7 21h12.6a1.7 1.7 0 0 0 1.7-1.7v-1.8"/>',
  refresh:
    '<path d="M20 5v5h-5"/><path d="M4 19v-5h5"/><path d="M5.6 9.3a7.3 7.3 0 0 1 12-2.8L20 9"/><path d="M18.4 14.7a7.3 7.3 0 0 1-12 2.8L4 15"/>',
  sun:
    '<circle cx="12" cy="12" r="4"/><path d="M12 2.5v2.2"/><path d="M12 19.3v2.2"/><path d="M4.9 4.9 6.5 6.5"/><path d="m17.5 17.5 1.6 1.6"/><path d="M2.5 12h2.2"/><path d="M19.3 12h2.2"/><path d="m4.9 19.1 1.6-1.6"/><path d="m17.5 6.5 1.6-1.6"/>',
  moon: '<path d="M20.2 14.6A8.4 8.4 0 0 1 9.4 3.8a8.5 8.5 0 1 0 10.8 10.8Z"/>',
  menu: '<path d="M4 7h16"/><path d="M4 12h16"/><path d="M4 17h16"/>',
  trash:
    '<path d="M4 7h16"/><path d="M9 7V4.8A.8.8 0 0 1 9.8 4h4.4a.8.8 0 0 1 .8.8V7"/><path d="M6.3 7l.8 12.2a1.8 1.8 0 0 0 1.8 1.7h6.2a1.8 1.8 0 0 0 1.8-1.7L17.7 7"/><path d="M10 11v5.5"/><path d="M14 11v5.5"/>',
  arrowRight: '<path d="M4.5 12h15"/><path d="m13.5 6 6 6-6 6"/>',
  terminal: '<path d="m5 7 5 5-5 5"/><path d="M12.5 17H19"/>',
  layers:
    '<path d="m12 3 9 5-9 5-9-5 9-5Z"/><path d="m3.5 12.5 8.5 4.7 8.5-4.7"/><path d="m3.5 16.8 8.5 4.7 8.5-4.7"/>',
  cpu:
    '<rect x="6" y="6" width="12" height="12" rx="2"/><rect x="9.5" y="9.5" width="5" height="5" rx="1"/><path d="M9 2.5V6"/><path d="M15 2.5V6"/><path d="M9 18v3.5"/><path d="M15 18v3.5"/><path d="M2.5 9H6"/><path d="M2.5 15H6"/><path d="M18 9h3.5"/><path d="M18 15h3.5"/>',
  spark:
    '<path d="M12 2.8c.7 5 3.7 8 8.7 8.7-5 .7-8 3.7-8.7 8.7-.7-5-3.7-8-8.7-8.7 5-.7 8-3.7 8.7-8.7Z"/>',
  clock: '<circle cx="12" cy="12" r="8.5"/><path d="M12 7.5V12l3 1.8"/>',
  braces: '<path d="M8.5 3.5c-2.2 0-3 1.2-3 3.1v2.6c0 1.5-.7 2.5-2 2.8 1.3.3 2 1.3 2 2.8v2.6c0 1.9.8 3.1 3 3.1"/><path d="M15.5 3.5c2.2 0 3 1.2 3 3.1v2.6c0 1.5.7 2.5 2 2.8-1.3.3-2 1.3-2 2.8v2.6c0 1.9-.8 3.1-3 3.1"/>',
  tree:
    '<circle cx="6" cy="5" r="2"/><circle cx="6" cy="19" r="2"/><circle cx="18" cy="12" r="2"/><path d="M6 7v10"/><path d="M6 12h10"/>',
  message:
    '<path d="M20.5 11.5a7.7 7.7 0 0 1-8.2 7.7 8.5 8.5 0 0 1-3.4-.8L4 20l1.5-4.2a7.4 7.4 0 0 1-1-3.8A7.7 7.7 0 0 1 12.8 4a7.7 7.7 0 0 1 7.7 7.5Z"/><path d="M9 11.5h.01"/><path d="M12.5 11.5h.01"/><path d="M16 11.5h.01"/>',
  copy:
    '<rect x="8" y="8" width="12" height="12" rx="2.2"/><path d="M16 8V6.2A2.2 2.2 0 0 0 13.8 4H6.2A2.2 2.2 0 0 0 4 6.2v7.6A2.2 2.2 0 0 0 6.2 16H8"/>',
  info: '<circle cx="12" cy="12" r="8.5"/><path d="M12 11v5"/><path d="M12 7.8h.01"/>',
  chevronLeft: '<path d="m14.5 5.5-6.5 6.5 6.5 6.5"/>',
  chevronRight: '<path d="m9.5 5.5 6.5 6.5-6.5 6.5"/>',
  upload:
    '<path d="M12 16V5"/><path d="m7.5 9.5 4.5-4.5 4.5 4.5"/><path d="M4 17.5v1.8A1.7 1.7 0 0 0 5.7 21h12.6a1.7 1.7 0 0 0 1.7-1.7v-1.8"/>',
  shield: '<path d="M12 3 4.5 5.8v5.7c0 4.3 3 8.4 7.5 9.7 4.5-1.3 7.5-5.4 7.5-9.7V5.8L12 3Z"/><path d="m8.8 12 2.2 2.2 4.2-4.4"/>',
  heart: '<path d="M12 20.2S4 15.4 4 9.7A4.3 4.3 0 0 1 12 7.4a4.3 4.3 0 0 1 8 2.3c0 5.7-8 10.5-8 10.5Z"/>',
};

export function icon(name: string, className = ""): string {
  const body = PATHS[name] ?? PATHS.info;
  return `<svg class="ico ${className}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${body}</svg>`;
}

export function brandMark(): string {
  return `<svg viewBox="0 0 48 48" aria-hidden="true">
    <rect x="2" y="2" width="44" height="44" rx="13" fill="currentColor"/>
    <circle cx="24" cy="24" r="12.5" fill="none" stroke="var(--brand-cream)" stroke-width="4.2"
      stroke-linecap="round" stroke-dasharray="61 18" transform="rotate(-52 24 24)"/>
    <circle cx="34.2" cy="13.8" r="3.4" fill="var(--honey)"/>
    <circle cx="14.4" cy="34.2" r="2.2" fill="var(--olive)"/>
  </svg>`;
}

export function illustrationDrop(): string {
  return `<svg class="illus illus-drop" viewBox="0 0 220 150" aria-hidden="true">
    <ellipse cx="110" cy="132" rx="78" ry="10" fill="var(--line)" opacity=".55"/>
    <circle cx="52" cy="44" r="30" fill="var(--honey-soft)"/>
    <circle cx="176" cy="96" r="26" fill="var(--olive-soft)"/>
    <path d="M58 56h44l10 12h52a10 10 0 0 1 10 10v38a10 10 0 0 1-10 10H58a10 10 0 0 1-10-10V66a10 10 0 0 1 10-10Z" fill="var(--clay)"/>
    <path d="M48 84h124v34a10 10 0 0 1-10 10H58a10 10 0 0 1-10-10V84Z" fill="var(--clay-strong)"/>
    <rect x="74" y="44" width="58" height="46" rx="7" fill="var(--surface)" stroke="var(--line)" stroke-width="2"/>
    <path d="M86 58h24" stroke="var(--honey)" stroke-width="4" stroke-linecap="round"/>
    <path d="M86 68h34" stroke="var(--line)" stroke-width="4" stroke-linecap="round"/>
    <path d="M86 78h18" stroke="var(--line)" stroke-width="4" stroke-linecap="round"/>
    <path d="M155 30c.7 5.2 3.7 8.2 8.9 8.9-5.2.7-8.2 3.7-8.9 8.9-.7-5.2-3.7-8.2-8.9-8.9 5.2-.7 8.2-3.7 8.9-8.9Z" fill="var(--honey)"/>
    <circle cx="118" cy="22" r="4" fill="var(--olive)"/>
  </svg>`;
}

export function illustrationPackages(): string {
  return `<svg class="illus" viewBox="0 0 220 150" aria-hidden="true">
    <ellipse cx="110" cy="134" rx="74" ry="9" fill="var(--line)" opacity=".55"/>
    <circle cx="62" cy="42" r="24" fill="var(--olive-soft)"/>
    <circle cx="168" cy="46" r="18" fill="var(--clay-soft)"/>
    <path d="M110 42 168 72v44l-58 30-58-30V72l58-30Z" fill="var(--honey-soft)" stroke="var(--honey)" stroke-width="2.5" stroke-linejoin="round"/>
    <path d="m52 72 58 30 58-30" fill="none" stroke="var(--honey)" stroke-width="2.5" stroke-linejoin="round"/>
    <path d="M110 102v44" fill="none" stroke="var(--honey)" stroke-width="2.5"/>
    <path d="M110 42v30" fill="none" stroke="var(--honey)" stroke-width="2.5" opacity=".35"/>
    <path d="M52 72 110 42l58 30-58 30-58-30Z" fill="var(--surface)" opacity=".55"/>
    <path d="M94 64h32" stroke="var(--clay)" stroke-width="4" stroke-linecap="round"/>
    <circle cx="84" cy="98" r="10" fill="var(--surface)" stroke="var(--line)" stroke-width="2"/>
    <path d="M84 94v8M80 98h8" stroke="var(--olive)" stroke-width="2.4" stroke-linecap="round"/>
    <path d="M158 24c.6 4.6 3.3 7.3 7.9 7.9-4.6.6-7.3 3.3-7.9 7.9-.6-4.6-3.3-7.3-7.9-7.9 4.6-.6 7.3-3.3 7.9-7.9Z" fill="var(--honey)"/>
  </svg>`;
}

export function illustrationRecents(): string {
  return `<svg class="illus" viewBox="0 0 220 150" aria-hidden="true">
    <ellipse cx="110" cy="134" rx="72" ry="9" fill="var(--line)" opacity=".55"/>
    <circle cx="44" cy="50" r="22" fill="var(--clay-soft)"/>
    <circle cx="180" cy="64" r="18" fill="var(--honey-soft)"/>
    <rect x="52" y="52" width="86" height="60" rx="12" fill="var(--surface)" stroke="var(--line)" stroke-width="2.5" transform="rotate(-6 95 82)"/>
    <rect x="82" y="44" width="94" height="68" rx="13" fill="var(--surface)" stroke="var(--clay)" stroke-width="2.5"/>
    <circle cx="129" cy="80" r="21" fill="var(--paper)" stroke="var(--clay)" stroke-width="3"/>
    <path d="M129 68v12l8 5" fill="none" stroke="var(--clay)" stroke-width="3" stroke-linecap="round" stroke-linejoin="round"/>
    <path d="M100 56h28" stroke="var(--honey)" stroke-width="4" stroke-linecap="round"/>
    <path d="M100 100h42" stroke="var(--line)" stroke-width="4" stroke-linecap="round"/>
    <path d="M168 34c.6 4.4 3.1 6.9 7.5 7.5-4.4.6-6.9 3.1-7.5 7.5-.6-4.4-3.1-6.9-7.5-7.5 4.4-.6 6.9-3.1 7.5-7.5Z" fill="var(--olive)"/>
    <path d="M38 96l7 7 12-13" fill="none" stroke="var(--olive)" stroke-width="3.2" stroke-linecap="round" stroke-linejoin="round"/>
  </svg>`;
}

export function illustrationRoot(): string {
  return `<svg class="illus illus-small" viewBox="0 0 160 110" aria-hidden="true">
    <circle cx="80" cy="56" r="40" fill="var(--honey-soft)"/>
    <rect x="58" y="48" width="44" height="34" rx="8" fill="var(--clay)"/>
    <path d="M66 48v-8a14 14 0 0 1 28 0v8" fill="none" stroke="var(--clay)" stroke-width="6" stroke-linecap="round"/>
    <circle cx="80" cy="63" r="5" fill="var(--brand-cream)"/>
    <path d="M80 68v6" stroke="var(--brand-cream)" stroke-width="4" stroke-linecap="round"/>
  </svg>`;
}
