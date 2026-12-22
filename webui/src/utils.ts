export function formatDuration(totalSeconds: number): string {
  const s = Math.max(0, Math.floor(totalSeconds));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const sec = s % 60;
  if (h > 0) return `${h}h ${m}m`;
  if (m > 0) return `${m}m ${sec}s`;
  return `${sec}s`;
}

export function formatTimestampMs(ms: number): string {
  const totalSec = Math.max(0, Math.floor(ms / 1000));
  const h = Math.floor(totalSec / 3600);
  const m = Math.floor((totalSec % 3600) / 60);
  const s = totalSec % 60;
  const pad = (n: number) => String(n).padStart(2, "0");
  if (h > 0) return `${h}:${pad(m)}:${pad(s)}`;
  return `${m}:${pad(s)}`;
}

export function parseTimestampToMs(raw: string): number | null {
  const trimmed = raw.trim();
  if (!trimmed) return null;
  if (/^\d+$/.test(trimmed)) {
    return Number(trimmed) * 1000;
  }
  const parts = trimmed.split(":");
  if (parts.length === 2 || parts.length === 3) {
    if (!parts.every((p) => /^\d+$/.test(p))) return null;
    const nums = parts.map(Number);
    if (parts.length === 2) {
      const [m, s] = nums;
      if (s >= 60) return null;
      return (m * 60 + s) * 1000;
    }
    const [h, m, s] = nums;
    if (m >= 60 || s >= 60) return null;
    return (h * 3600 + m * 60 + s) * 1000;
  }
  return null;
}

/** A whole number from 0 to `max`. Nothing typed means 0. */
export function parseCount(raw: string, max: number): number | null {
  const n = Number(raw.trim());
  return n >= 0 && n <= max ? Math.round(n) : null;
}

/** The entries of a list typed with commas (Latin or Arabic), without repeats. */
export function splitList(raw: string): string[] {
  const entries = new Map<string, string>();
  for (const part of raw.split(/[,\u060c]/)) {
    const entry = part.trim();
    const key = entry.toLowerCase();
    if (entry && !entries.has(key)) entries.set(key, entry);
  }
  return [...entries.values()];
}

export const errorText = (err: unknown) => (err instanceof Error ? err.message : String(err));

export function isValidHexColor(value: string): boolean {
  return /^#[0-9a-fA-F]{6}$/.test(value.trim());
}

export function isValidFocusSchedule(value: string): boolean {
  const trimmed = value.trim();
  if (!trimmed) return true;
  return /^([01]\d|2[0-3]):[0-5]\d-([01]\d|2[0-3]):[0-5]\d$/.test(trimmed);
}

export function downloadTextFile(filename: string, content: string, mime = "application/json"): void {
  const blob = new Blob([content], { type: mime });
  const url = URL.createObjectURL(blob);
  const link = document.createElement("a");
  link.href = url;
  link.download = filename;
  document.body.appendChild(link);
  link.click();
  document.body.removeChild(link);
  window.setTimeout(() => URL.revokeObjectURL(url), 1000);
}

export async function copyToClipboard(text: string): Promise<boolean> {
  try {
    if (navigator.clipboard && typeof navigator.clipboard.writeText === "function") {
      await navigator.clipboard.writeText(text);
      return true;
    }
  } catch {
    // Fallback to execCommand below for restricted WebViews.
  }
  try {
    const ta = document.createElement("textarea");
    ta.value = text;
    ta.setAttribute("readonly", "true");
    ta.style.position = "fixed";
    ta.style.opacity = "0";
    document.body.appendChild(ta);
    ta.select();
    const ok = document.execCommand("copy");
    document.body.removeChild(ta);
    return ok;
  } catch {
    return false;
  }
}
