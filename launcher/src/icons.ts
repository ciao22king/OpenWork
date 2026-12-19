// Hand-drawn 24px line icons. Every icon shares the same stroke, caps and join.
const PATHS: Record<string, string> = {
  home: '<path d="M3.5 10.8 12 3.8l8.5 7"/><path d="M5.5 9.4v10.1a1 1 0 0 0 1 1h3.3v-5.8h4.4v5.8h3.3a1 1 0 0 0 1-1V9.4"/>',
  store:
    '<path d="M4 9.5 5.5 4h13L20 9.5"/><path d="M4 9.5a2.7 2.7 0 0 0 5.3 0 2.7 2.7 0 0 0 5.4 0 2.7 2.7 0 0 0 5.3 0"/><path d="M5.5 12.2V20h13v-7.8"/><path d="M9.5 20v-4.6h5V20"/>',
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
  play: '<path d="M7 4.8v14.4a1 1 0 0 0 1.5.86l11.6-7.2a1 1 0 0 0 0-1.72L8.5 3.94A1 1 0 0 0 7 4.8Z"/>',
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
  chevronDown: '<path d="m5.5 9.5 6.5 6.5 6.5-6.5"/>',
  upload:
    '<path d="M12 16V5"/><path d="m7.5 9.5 4.5-4.5 4.5 4.5"/><path d="M4 17.5v1.8A1.7 1.7 0 0 0 5.7 21h12.6a1.7 1.7 0 0 0 1.7-1.7v-1.8"/>',
  shield: '<path d="M12 3 4.5 5.8v5.7c0 4.3 3 8.4 7.5 9.7 4.5-1.3 7.5-5.4 7.5-9.7V5.8L12 3Z"/><path d="m8.8 12 2.2 2.2 4.2-4.4"/>',
  heart:
    '<path d="M12 20.2S4 15.4 4 9.7A4.3 4.3 0 0 1 12 7.4a4.3 4.3 0 0 1 8 2.3c0 5.7-8 10.5-8 10.5Z"/>',
  book:
    '<path d="M4 5.5A2.5 2.5 0 0 1 6.5 3H12v17H6.5A2.5 2.5 0 0 0 4 22V5.5Z"/><path d="M20 5.5A2.5 2.5 0 0 0 17.5 3H12v17h5.5A2.5 2.5 0 0 1 20 22V5.5Z"/>',
  activity: '<path d="M3 12h4l2.5-7 4.5 14 2.5-7H21"/>',
  search: '<circle cx="11" cy="11" r="6.5"/><path d="m16 16 4.5 4.5"/>',
  plus: '<path d="M12 5v14"/><path d="M5 12h14"/>',
  grid:
    '<rect x="3.5" y="3.5" width="7" height="7" rx="1.6"/><rect x="13.5" y="3.5" width="7" height="7" rx="1.6"/><rect x="3.5" y="13.5" width="7" height="7" rx="1.6"/><rect x="13.5" y="13.5" width="7" height="7" rx="1.6"/>',
  external:
    '<path d="M14 4h6v6"/><path d="M20 4 11 13"/><path d="M18 13.5v4.8A1.7 1.7 0 0 1 16.3 20H5.7A1.7 1.7 0 0 1 4 18.3V7.7A1.7 1.7 0 0 1 5.7 6h4.8"/>',
  wrench:
    '<path d="M14.5 6.5a4.5 4.5 0 0 0 5.7 5.7l-7.8 7.8a2.2 2.2 0 0 1-3.1-3.1l7.8-7.8a4.5 4.5 0 0 0-5.7-5.7l2.9 2.9-1.2 2.5-2.5 1.2-2.9-2.9a4.5 4.5 0 0 0 5.7 5.7"/>',
  star: '<path d="m12 3.5 2.7 5.5 6 .9-4.3 4.2 1 6-5.4-2.8-5.4 2.8 1-6L3.3 9.9l6-.9L12 3.5Z"/>',
  wand: '<path d="m4 20 11-11"/><path d="m13.5 5.5 5 5"/><path d="M19 3v3"/><path d="M17.5 4.5h3"/><path d="M6 4v2"/><path d="M5 5h2"/><path d="M19 16v2"/><path d="M18 17h2"/>',
  command:
    '<path d="M9 6.5a2.5 2.5 0 1 0-2.5 2.5H9m0-2.5V17.5m0-11h6m0 0a2.5 2.5 0 1 1 2.5 2.5H15m0-2.5V17.5m0 0h-6m0 0a2.5 2.5 0 1 1-2.5-2.5H9m6 2.5a2.5 2.5 0 1 0 2.5-2.5H15"/>',
  rocket:
    '<path d="M12 15.5c-2.2 0-3.5-1.3-3.5-3.5C8.5 8 10 5 12 3c2 2 3.5 5 3.5 9 0 2.2-1.3 3.5-3.5 3.5Z"/><path d="M8.8 13.5 5 17.5l3.2-.4"/><path d="M15.2 13.5 19 17.5l-3.2-.4"/><path d="M10.5 18.5c.4 1 1 1.8 1.5 2.5.5-.7 1.1-1.5 1.5-2.5"/>',
};

export function icon(name: string, className = ""): string {
  const body = PATHS[name] ?? PATHS.info;
  return `<svg class="ico ${className}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${body}</svg>`;
}

// OpenWork mark: a rounded tile with an open ring, a honey spark and an olive
// dot. The ring opens toward the top right, where the spark sits.
export function brandMark(className = ""): string {
  return `<svg class="brand-svg ${className}" viewBox="0 0 64 64" aria-hidden="true">
    <defs>
      <linearGradient id="ow-clay" x1="0" y1="0" x2="1" y2="1">
        <stop offset="0" stop-color="#C26245"/>
        <stop offset="1" stop-color="#A34B32"/>
      </linearGradient>
    </defs>
    <rect x="2" y="2" width="60" height="60" rx="18" fill="url(#ow-clay)"/>
    <rect x="2" y="2" width="60" height="60" rx="18" fill="none" stroke="#FFFFFF" stroke-opacity=".14" stroke-width="1.5"/>
    <path d="M47 25.5A18.5 18.5 0 1 0 47.5 40" fill="none" stroke="#FBF7F2" stroke-width="6.2" stroke-linecap="round"/>
    <path d="M47.2 15.2c.8 5.8 4.2 9.2 10 10-5.8.8-9.2 4.2-10 10-.8-5.8-4.2-9.2-10-10 5.8-.8 9.2-4.2 10-10Z" fill="#D3913C"/>
    <circle cx="17.5" cy="46.5" r="4" fill="#5B7A52"/>
  </svg>`;
}

export function illustrationWelcome(): string {
  return `<svg class="illus" viewBox="0 0 280 200" aria-hidden="true">
    <circle cx="224" cy="42" r="34" fill="var(--honey-soft)"/>
    <circle cx="42" cy="150" r="28" fill="var(--olive-soft)"/>
    <rect x="58" y="48" width="150" height="104" rx="20" fill="var(--surface)" stroke="var(--line)" stroke-width="2.5"/>
    <rect x="58" y="48" width="150" height="26" rx="13" fill="var(--clay)"/>
    <circle cx="74" cy="61" r="3.2" fill="#FBF7F2" opacity=".9"/>
    <circle cx="85" cy="61" r="3.2" fill="#FBF7F2" opacity=".6"/>
    <circle cx="96" cy="61" r="3.2" fill="#FBF7F2" opacity=".4"/>
    <rect x="76" y="90" width="56" height="10" rx="5" fill="var(--honey)"/>
    <rect x="76" y="110" width="98" height="8" rx="4" fill="var(--line)"/>
    <rect x="76" y="126" width="72" height="8" rx="4" fill="var(--line)"/>
    <path d="M192 110c.8 5.8 4.2 9.2 10 10-5.8.8-9.2 4.2-10 10-.8-5.8-4.2-9.2-10-10 5.8-.8 9.2-4.2 10-10Z" fill="var(--honey)"/>
    <circle cx="182" cy="158" r="7" fill="var(--olive)"/>
  </svg>`;
}

export function illustrationDrop(): string {
  return `<svg class="illus illus-drop" viewBox="0 0 240 150" aria-hidden="true">
    <ellipse cx="120" cy="132" rx="84" ry="10" fill="var(--line)" opacity=".55"/>
    <circle cx="52" cy="44" r="30" fill="var(--honey-soft)"/>
    <circle cx="190" cy="96" r="26" fill="var(--olive-soft)"/>
    <path d="M62 56h46l10 12h54a10 10 0 0 1 10 10v38a10 10 0 0 1-10 10H62a10 10 0 0 1-10-10V66a10 10 0 0 1 10-10Z" fill="var(--clay)"/>
    <path d="M52 84h132v34a10 10 0 0 1-10 10H62a10 10 0 0 1-10-10V84Z" fill="var(--clay-strong)"/>
    <rect x="80" y="44" width="60" height="48" rx="8" fill="var(--surface)" stroke="var(--line)" stroke-width="2"/>
    <path d="M92 59h26" stroke="var(--honey)" stroke-width="4" stroke-linecap="round"/>
    <path d="M92 70h36" stroke="var(--line)" stroke-width="4" stroke-linecap="round"/>
    <path d="M92 80h18" stroke="var(--line)" stroke-width="4" stroke-linecap="round"/>
    <path d="M170 26c.7 5.2 3.7 8.2 8.9 8.9-5.2.7-8.2 3.7-8.9 8.9-.7-5.2-3.7-8.2-8.9-8.9 5.2-.7 8.2-3.7 8.9-8.9Z" fill="var(--honey)"/>
    <circle cx="124" cy="20" r="4" fill="var(--olive)"/>
  </svg>`;
}

export function illustrationStore(): string {
  return `<svg class="illus" viewBox="0 0 240 150" aria-hidden="true">
    <ellipse cx="120" cy="134" rx="80" ry="9" fill="var(--line)" opacity=".55"/>
    <circle cx="58" cy="40" r="22" fill="var(--olive-soft)"/>
    <circle cx="188" cy="46" r="18" fill="var(--clay-soft)"/>
    <path d="M62 66h116v56a10 10 0 0 1-10 10H72a10 10 0 0 1-10-10V66Z" fill="var(--surface)" stroke="var(--line)" stroke-width="2.5"/>
    <path d="M54 66 64 38h112l10 28a11 11 0 0 1-22 0 11 11 0 0 1-22 0 11 11 0 0 1-22 0 11 11 0 0 1-22 0 11 11 0 0 1-22 0 11 11 0 0 1-22 0Z" fill="var(--honey-soft)" stroke="var(--honey)" stroke-width="2.5" stroke-linejoin="round"/>
    <rect x="86" y="88" width="68" height="44" rx="8" fill="var(--paper)" stroke="var(--line)" stroke-width="2"/>
    <path d="M98 102h32" stroke="var(--clay)" stroke-width="4" stroke-linecap="round"/>
    <path d="M98 114h44" stroke="var(--line)" stroke-width="4" stroke-linecap="round"/>
    <path d="M186 20c.6 4.6 3.3 7.3 7.9 7.9-4.6.6-7.3 3.3-7.9 7.9-.6-4.6-3.3-7.3-7.9-7.9 4.6-.6 7.3-3.3 7.9-7.9Z" fill="var(--honey)"/>
  </svg>`;
}

export function illustrationProjects(): string {
  return `<svg class="illus" viewBox="0 0 240 150" aria-hidden="true">
    <ellipse cx="120" cy="134" rx="80" ry="9" fill="var(--line)" opacity=".55"/>
    <circle cx="196" cy="42" r="20" fill="var(--honey-soft)"/>
    <circle cx="44" cy="60" r="18" fill="var(--clay-soft)"/>
    <rect x="54" y="52" width="86" height="62" rx="12" fill="var(--surface)" stroke="var(--line)" stroke-width="2.5" transform="rotate(-5 97 83)"/>
    <rect x="84" y="44" width="98" height="70" rx="13" fill="var(--surface)" stroke="var(--clay)" stroke-width="2.5"/>
    <path d="M100 60h40" stroke="var(--honey)" stroke-width="4" stroke-linecap="round"/>
    <path d="M100 74h56" stroke="var(--line)" stroke-width="4" stroke-linecap="round"/>
    <path d="M100 88h34" stroke="var(--line)" stroke-width="4" stroke-linecap="round"/>
    <circle cx="166" cy="88" r="11" fill="var(--paper)" stroke="var(--olive)" stroke-width="2.5"/>
    <path d="m161 88 3.5 3.5 6-6.5" fill="none" stroke="var(--olive)" stroke-width="2.6" stroke-linecap="round" stroke-linejoin="round"/>
    <path d="M180 126c.6 4.4 3.1 6.9 7.5 7.5-4.4.6-6.9 3.1-7.5 7.5-.6-4.4-3.1-6.9-7.5-7.5 4.4-.6 6.9-3.1 7.5-7.5Z" fill="var(--honey)"/>
  </svg>`;
}

export function illustrationRecents(): string {
  return `<svg class="illus" viewBox="0 0 240 150" aria-hidden="true">
    <ellipse cx="120" cy="134" rx="78" ry="9" fill="var(--line)" opacity=".55"/>
    <circle cx="48" cy="50" r="22" fill="var(--clay-soft)"/>
    <circle cx="196" cy="64" r="18" fill="var(--honey-soft)"/>
    <rect x="56" y="52" width="92" height="62" rx="12" fill="var(--surface)" stroke="var(--line)" stroke-width="2.5" transform="rotate(-6 102 83)"/>
    <rect x="88" y="44" width="100" height="70" rx="13" fill="var(--surface)" stroke="var(--clay)" stroke-width="2.5"/>
    <circle cx="138" cy="80" r="21" fill="var(--paper)" stroke="var(--clay)" stroke-width="3"/>
    <path d="M138 68v12l8 5" fill="none" stroke="var(--clay)" stroke-width="3" stroke-linecap="round" stroke-linejoin="round"/>
    <path d="M106 56h30" stroke="var(--honey)" stroke-width="4" stroke-linecap="round"/>
    <path d="M106 100h44" stroke="var(--line)" stroke-width="4" stroke-linecap="round"/>
  </svg>`;
}

export function illustrationHelp(): string {
  return `<svg class="illus" viewBox="0 0 240 150" aria-hidden="true">
    <ellipse cx="120" cy="134" rx="76" ry="9" fill="var(--line)" opacity=".55"/>
    <circle cx="56" cy="46" r="24" fill="var(--olive-soft)"/>
    <path d="M62 44c0-22 14-32 34-32h50c20 0 34 12 34 34v58a12 12 0 0 1-12 12H92a30 30 0 0 1-30-30V44Z" fill="var(--surface)" stroke="var(--line)" stroke-width="2.5"/>
    <path d="M96 46h54" stroke="var(--clay)" stroke-width="5" stroke-linecap="round"/>
    <path d="M96 62h44" stroke="var(--line)" stroke-width="4" stroke-linecap="round"/>
    <path d="M96 76h50" stroke="var(--line)" stroke-width="4" stroke-linecap="round"/>
    <circle cx="168" cy="102" r="20" fill="var(--honey-soft)" stroke="var(--honey)" stroke-width="2.5"/>
    <path d="M162 99c0-3.5 2.8-6 6.4-6s6.1 2.3 6.1 5.4c0 4.2-5.3 4-5.3 7.4" fill="none" stroke="var(--clay)" stroke-width="2.8" stroke-linecap="round"/>
    <circle cx="169.4" cy="112.4" r="1.9" fill="var(--clay)"/>
    <path d="M196 26c.6 4.6 3.3 7.3 7.9 7.9-4.6.6-7.3 3.3-7.9 7.9-.6-4.6-3.3-7.3-7.9-7.9 4.6-.6 7.3-3.3 7.9-7.9Z" fill="var(--honey)"/>
  </svg>`;
}
