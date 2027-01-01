import type { ComponentProps } from "react";
import Markdown, { type Components } from "react-markdown";
import remarkGfm from "remark-gfm";
import { isLocalPicture, underCdn } from "./cdn";
import { openExternal } from "./components/Links";
import { cn } from "./components/ui/cn";

/** The only elements rendered (spec 7.2); anything else is unwrapped to its text. Same list as the console. */
const ALLOWED_ELEMENTS = [
  "p", "h1", "h2", "h3", "h4", "h5", "h6", "strong", "em", "del", "ul", "ol", "li", "blockquote", "code", "pre",
  "hr", "a", "img", "table", "thead", "tbody", "tr", "th", "td", "br",
];

const isHttp = (url: string) => /^https?:\/\//i.test(url);

type Own<T extends keyof React.JSX.IntrinsicElements> = Omit<ComponentProps<T>, "node"> & { node?: unknown };
const strip = <P extends { node?: unknown }>({ node: _n, ...rest }: P) => rest;

// Headings never exceed h3 size.
const heading = (level: number, cls: string) => (props: Own<"h1">) => (
  <p role="heading" aria-level={level} dir="auto" className={cls} {...strip(props)} />
);

function buildComponents(cdn: string): Components {
  return {
    h1: heading(1, "mt-4 mb-2 text-lg font-semibold"),
    h2: heading(2, "mt-4 mb-2 text-lg font-semibold"),
    h3: heading(3, "mt-3 mb-1.5 text-base font-semibold"),
    h4: heading(4, "mt-3 mb-1.5 text-base font-medium"),
    h5: heading(5, "mt-3 mb-1.5 text-sm font-semibold"),
    h6: heading(6, "mt-3 mb-1.5 text-sm font-medium text-foreground/60"),
    p: (p) => <p dir="auto" className="my-2 leading-relaxed" {...strip(p)} />,
    ul: (p) => <ul dir="auto" className="my-2 list-disc ps-6" {...strip(p)} />,
    ol: (p) => <ol dir="auto" className="my-2 list-decimal ps-6" {...strip(p)} />,
    li: (p) => <li dir="auto" className="my-0.5" {...strip(p)} />,
    blockquote: (p) => <blockquote dir="auto" className="my-2 border-s-4 border-foreground/20 ps-3 text-foreground/70" {...strip(p)} />,
    hr: (p) => <hr className="my-4 border-foreground/15" {...strip(p)} />,
    code: (p) => (
      <code {...strip(p)} className={cn("rounded bg-foreground/10 px-1 py-0.5 font-mono text-[0.85em]", p.className)} />
    ),
    pre: (p) => (
      <pre dir="auto" className="my-2 overflow-x-auto rounded-md bg-foreground/10 p-3 font-mono text-sm [&>code]:bg-transparent [&>code]:p-0" {...strip(p)} />
    ),
    table: (p) => (
      <div className="my-2 overflow-x-auto">
        <table className="w-full border-collapse text-sm" {...strip(p)} />
      </div>
    ),
    th: (p) => <th dir="auto" className="border border-foreground/15 px-2 py-1 text-start font-medium" {...strip(p)} />,
    td: (p) => <td dir="auto" className="border border-foreground/15 px-2 py-1" {...strip(p)} />,
    // The webview can't open windows: http(s) links go to the system browser through the core.
    a: ({ node: _n, href, children }) =>
      href && isHttp(href) && !isLocalPicture(href) ? (
        <a href={href} rel="noreferrer noopener" onClick={openExternal} className="text-accent underline underline-offset-2">
          {children}
        </a>
      ) : (
        <span>{children}</span>
      ),
    // Customer content may only show images from the CDN, and a private game's own.
    img: ({ node: _n, src, alt }) =>
      typeof src === "string" && (underCdn(cdn, src) || isLocalPicture(src)) ? (
        <img src={src} alt={alt ?? ""} loading="lazy" className="my-2 h-auto max-w-full rounded-md" />
      ) : null,
  };
}

/**
 * Safe Markdown for customer content: raw HTML is dropped, only http(s) links (opened in the system
 * browser), images only from `cdn` (the baked CDN URL, `PublicConfig.cdn`). Same rules as the console preview.
 */
export function SafeMarkdown({ markdown, cdn, className }: { markdown: string; cdn: string; className?: string }) {
  return (
    <div className={cn("text-sm break-words", className)}>
      <Markdown
        remarkPlugins={[remarkGfm]}
        skipHtml
        allowedElements={ALLOWED_ELEMENTS}
        unwrapDisallowed
        urlTransform={(url) => (isHttp(url) || isLocalPicture(url) ? url : "")}
        components={buildComponents(cdn)}
      >
        {markdown}
      </Markdown>
    </div>
  );
}
