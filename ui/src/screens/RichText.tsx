import type { MouseEvent } from "react";
import Markdown, { type Components, type Options } from "react-markdown";
import rehypeHighlight from "rehype-highlight";
import rehypeRaw from "rehype-raw";
import rehypeSanitize from "rehype-sanitize";
import remarkGfm from "remark-gfm";
import { ChevronIcon } from "../icons/GitHubIcons.tsx";
import { Tooltip } from "./Tooltip.tsx";

// The one place a GitHub body (description, comment, review, release notes) becomes rich text:
// GitHub-flavoured Markdown with GitHub's safe HTML subset. rehype-raw parses the raw HTML, then
// rehype-sanitize applies its default schema, which follows GitHub's: scripts, event handlers and
// unsafe link protocols are removed, HTML comments never render, and a disallowed tag such as
// <style> is dropped with its content left as inert text. The order matters: sanitize must see
// what raw parsed. `pard/rich-text` keeps the Markdown packages out of every other file.
// Links do not navigate the app's window: opening them in the browser arrives with an engine
// command for it.
// Fenced code is colored last, from the language written on the fence (never guessed: an
// unlabeled block stays plain), with the `syntax/*` tokens through the `.hljs-*` rules in base.css.
const PLUGINS = [remarkGfm];
const HTML_PLUGINS = [rehypeRaw, rehypeSanitize, [rehypeHighlight, { detect: false }]] as NonNullable<Options["rehypePlugins"]>;
const COMPONENTS: Components = {
  // A fenced block is code: the monospace utility, scrolling inside the block only.
  pre: ({ children }) => <pre className="code-block">{children}</pre>,
  // A disclosure: the chevron shows which way it goes (both are drawn, base.css shows one).
  summary: ({ children }) => (
    <summary>
      <ChevronIcon direction="right" className="summary-closed" />
      <ChevronIcon direction="down" className="summary-open" />
      {children}
    </summary>
  ),
  a: ({ href, children }) => (
    <Tooltip label={href}>
      {(trigger) => (
        <a href={href} onClick={(e: MouseEvent) => e.preventDefault()} {...trigger}>
          {children}
        </a>
      )}
    </Tooltip>
  ),
};

/** The typography every rich text takes (base.css): the one class other read views reuse. */
export const RICH_TEXT_CLASS = "markdown";

/** A GitHub body as rich text, in its own block; `className` adds the caller's size and spacing. */
export function RichText({ children, className }: { children: string; className?: string }) {
  return (
    <div className={className === undefined ? RICH_TEXT_CLASS : `${RICH_TEXT_CLASS} ${className}`}>
      <Markdown remarkPlugins={PLUGINS} rehypePlugins={HTML_PLUGINS} components={COMPONENTS}>
        {children}
      </Markdown>
    </div>
  );
}
