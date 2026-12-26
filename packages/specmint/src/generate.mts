import type { Binding } from "./binding.mts";
import { namePrefix } from "./load.mts";

export function allIndices(entries: unknown[]): number[] {
  return entries.map((_, index) => index);
}

export function generateEntries(
  binding: typeof Binding,
  options: Binding.GenerateOptionsJs,
  entries: Binding.ConfigEntryJs[],
  only: number[],
  on: {
    started?: (entry: Binding.ConfigEntryJs) => void;
    generated: (entry: Binding.ConfigEntryJs, report: Binding.GenerateReportJs) => void;
    failed: (entry: Binding.ConfigEntryJs, message: string) => void;
  },
): void {
  for (const index of only) {
    const entry = entries[index];
    on.started?.(entry);
    let report: Binding.GenerateReportJs;
    try {
      report = binding.generate({ ...options, configJson: entry.configJson ?? options.configJson });
    } catch (err) {
      on.failed(entry, `${namePrefix(entry)}${(err as Error).message}`);
      continue;
    }
    on.generated(entry, report);
  }
}
