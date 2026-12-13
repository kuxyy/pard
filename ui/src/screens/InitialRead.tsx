import type { InitialReadView } from "../ipc/bindings.ts";
import { initialReadPercent, initialReadText } from "./initial-read.ts";

/** The first full read of each source, one row per scope, while it runs. */
export function InitialRead({ reads }: { reads: InitialReadView[] }) {
  return (
    <ul className="initial-read" aria-label="Initial read">
      {reads.map((r) => {
        const percent = initialReadPercent(r);
        return (
          <li key={r.what} className="initial-read-row">
            <span className="initial-read-what">{r.what}</span>
            <span className="secondary mono">{initialReadText(r)}</span>
            <span
              className="meter"
              role="progressbar"
              aria-label={r.what}
              aria-valuemin={0}
              aria-valuemax={100}
              aria-valuenow={percent ?? undefined}
            >
              <span
                className={percent === null ? "meter-fill unknown" : "meter-fill"}
                style={{ width: `${percent ?? 100}%` }}
              />
            </span>
          </li>
        );
      })}
    </ul>
  );
}
