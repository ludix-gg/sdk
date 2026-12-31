/**
 * Whether `url` is a private game's picture or video, as the launcher serves it on this computer (`picture_address` in
 * `crates/ludix-launcher/src/private_games.rs`).
 */
export function isLocalPicture(url: string): boolean {
  return /^(?:http:\/\/ludix-media\.localhost|ludix-media:\/\/localhost)\/[\w-]{1,64}\/[0-9a-f]{64}\.[a-z0-9]{1,5}$/.test(url);
}

/**
 * Whether `candidate` is on the baked CDN: same scheme, host and port (default ports compare equal), a path
 * under the CDN's path prefix followed by "/", and no userinfo. The twin of `under_cdn` in
 * `crates/ludix-launcher/src/content.rs`; a prefix like `/public` does not match `/publicity/…`.
 */
export function underCdn(cdn: string, candidate: string): boolean {
  let base: URL;
  let url: URL;
  try {
    base = new URL(cdn);
    url = new URL(candidate);
  } catch {
    return false;
  }
  if (base.protocol !== "http:" && base.protocol !== "https:") return false;
  const prefix = `${base.pathname.replace(/\/+$/, "")}/`;
  return (
    url.username === "" &&
    url.password === "" &&
    url.protocol === base.protocol &&
    url.hostname !== "" &&
    url.hostname === base.hostname &&
    url.port === base.port && // "" for the scheme's default port
    url.pathname.startsWith(prefix)
  );
}
