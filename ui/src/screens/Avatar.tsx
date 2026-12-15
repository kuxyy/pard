import { useState } from "react";
import type { AssigneeView } from "../ipc/bindings.ts";
import { initial } from "./issue-detail.ts";

/**
 * A round avatar of `size` px, `--size-avatar` when left out. Without an avatar URL, or when the image fails to load (offline),
 * it shows the login's first letter in the theme's tokens. Decorative: the caller names the person.
 */
export function Avatar({ assignee, size }: { assignee: AssigneeView; size?: number }) {
  const [failed, setFailed] = useState(false);
  const side = size ?? "var(--size-avatar)";
  // eslint-disable-next-line pard/no-literal-type -- the initial scales with the circle it fills, not with a text style
  const style = { width: side, height: side, fontSize: `calc(${size === undefined ? side : `${size}px`} * 0.62)` };
  if (assignee.avatar_url === "" || failed) {
    return (
      <span className="avatar avatar-initial" style={style} aria-hidden="true">
        {initial(assignee.login)}
      </span>
    );
  }
  return (
    <img
      className="avatar"
      src={assignee.avatar_url}
      alt=""
      aria-hidden="true"
      width={size}
      height={size}
      style={style}
      onError={() => setFailed(true)}
    />
  );
}
