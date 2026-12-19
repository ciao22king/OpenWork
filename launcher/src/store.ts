import type { PackageInfo, StoreIndex, StoreIndexPackage } from "./types";

export const STORE_INDEX_URL =
  "https://raw.githubusercontent.com/ciao22king/OpenWork/main/docs/store/index.json";

export const STORE_TYPES = ["gui", "cli", "web", "library", "demo"] as const;
export type StoreSort = "name" | "installed" | "language" | "category" | "size";

export interface StoreItem extends PackageInfo {
  source: "local" | "index" | "both";
}

export function indexPackageToInfo(item: StoreIndexPackage): PackageInfo {
  return {
    name: item.name,
    version: item.version,
    description: item.description,
    language: item.language,
    sourcePath: item.sourcePath ?? null,
    installed: false,
    installedPath: null,
    author: item.author || "OpenWork",
    kind: item.kind || "cli",
    category: item.category || "Utilities",
    tags: item.tags ?? [],
    license: item.license || "Apache-2.0",
    homepage: item.homepage || "",
    displayName: item.displayName || item.name,
    entry: item.entry || "",
    files: item.files ?? [],
    size: item.size ?? 0,
    packageType: item.type || item.kind || "cli",
    screenshot: item.screenshot || "",
  };
}

// Merge the local package list with the published store index. The local list
// keeps install state; the index fills metadata and adds packages that are
// not in the checkout.
export function mergeCatalog(local: PackageInfo[], remote: StoreIndexPackage[]): StoreItem[] {
  const byName = new Map<string, StoreItem>();
  for (const item of local) {
    byName.set(item.name, { ...item, source: "local" });
  }
  for (const raw of remote) {
    const remoteItem = indexPackageToInfo(raw);
    const existing = byName.get(remoteItem.name);
    if (existing) {
      byName.set(remoteItem.name, {
        ...remoteItem,
        sourcePath: existing.sourcePath ?? remoteItem.sourcePath,
        installed: existing.installed,
        installedPath: existing.installedPath,
        source: "both",
      });
    } else {
      byName.set(remoteItem.name, { ...remoteItem, source: "index" });
    }
  }
  return [...byName.values()];
}

export function storeCategories(items: StoreItem[]): string[] {
  const seen: string[] = [];
  for (const item of items) {
    if (item.category && !seen.includes(item.category)) seen.push(item.category);
  }
  return seen.sort((a, b) => a.localeCompare(b));
}

export function storeLanguages(items: StoreItem[]): string[] {
  const seen: string[] = [];
  for (const item of items) {
    if (item.language && !seen.includes(item.language)) seen.push(item.language);
  }
  return seen.sort((a, b) => a.localeCompare(b));
}

export interface StoreQuery {
  search: string;
  category: string;
  language: string;
  type: string;
  sort: StoreSort;
}

export function filterStore(items: StoreItem[], query: StoreQuery): StoreItem[] {
  const needle = query.search.trim().toLowerCase();
  const filtered = items.filter((item) => {
    if (query.category && query.category !== "all" && item.category !== query.category) {
      return false;
    }
    if (query.language && query.language !== "all" && item.language !== query.language) {
      return false;
    }
    if (query.type && query.type !== "all" && item.packageType !== query.type) {
      return false;
    }
    if (!needle) return true;
    const haystack = [
      item.name,
      item.displayName,
      item.description,
      item.language,
      item.category,
      item.author,
      item.packageType,
      ...item.tags,
    ]
      .join(" ")
      .toLowerCase();
    return needle.split(/\s+/).every((word) => haystack.includes(word));
  });
  const sorted = [...filtered];
  sorted.sort((a, b) => {
    switch (query.sort) {
      case "installed":
        return Number(b.installed) - Number(a.installed) || a.displayName.localeCompare(b.displayName);
      case "language":
        return a.language.localeCompare(b.language) || a.displayName.localeCompare(b.displayName);
      case "category":
        return a.category.localeCompare(b.category) || a.displayName.localeCompare(b.displayName);
      case "size":
        return b.size - a.size || a.displayName.localeCompare(b.displayName);
      default:
        return a.displayName.localeCompare(b.displayName);
    }
  });
  return sorted;
}

export function formatBytes(bytes: number): string {
  if (!bytes || bytes <= 0) return "—";
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

export async function fetchStoreIndex(timeoutMs = 3500): Promise<StoreIndex | null> {
  if (typeof fetch !== "function") return null;
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), timeoutMs);
  try {
    const response = await fetch(STORE_INDEX_URL, { signal: controller.signal });
    if (!response.ok) return null;
    const data = (await response.json()) as StoreIndex;
    if (!data || !Array.isArray(data.packages)) return null;
    return data;
  } catch {
    return null;
  } finally {
    clearTimeout(timer);
  }
}

export function matchesSearch(text: string, needle: string): boolean {
  const words = needle.trim().toLowerCase().split(/\s+/).filter(Boolean);
  if (words.length === 0) return true;
  const haystack = text.toLowerCase();
  return words.every((word) => haystack.includes(word));
}
