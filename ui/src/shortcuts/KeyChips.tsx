import "./Keys.css";

/** Key chips; `className` is the chip's class (`key`, or a screen's own `*-key`). */
export function KeyChips({ keys, className = "key" }: { keys: readonly string[]; className?: string }) {
  return (
    <>
      {keys.map((chip, i) => (
        <kbd key={`${chip}-${i}`} className={className}>
          {chip}
        </kbd>
      ))}
    </>
  );
}
