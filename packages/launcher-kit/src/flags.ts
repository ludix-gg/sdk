// The pictures of the flags the page can show, by code. A build registers only the ones its languages use (a template's
// generated config has them); the console's preview registers all of them.
let images: Readonly<Record<string, string>> = {};

/** Adds flag pictures: code → SVG source, from `@ludix/launcher-kit/flags.json`. */
export function registerFlags(svgs: Readonly<Record<string, string>>): void {
  images = { ...images, ...svgs };
}

/** The picture of flag `code` as a URL for an `<img>` (where an SVG can't run anything), if it is registered. */
export function flagUrl(code: string): string | undefined {
  return Object.hasOwn(images, code) ? `data:image/svg+xml,${encodeURIComponent(images[code]!)}` : undefined;
}
