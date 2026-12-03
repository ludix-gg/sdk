import { useEffect, useState } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { core } from "../core";

/** `override`, else the baked CDN URL (`PublicConfig.cdn`); "" outside Tauri or until the config is read. */
export function useCdn(override: string | undefined): string {
  const [cdn, setCdn] = useState("");
  useEffect(() => {
    if (override !== undefined || !isTauri()) return;
    let live = true;
    core.config().then(
      (c) => live && setCdn(c.cdn),
      () => {},
    );
    return () => {
      live = false;
    };
  }, [override]);
  return override ?? cdn;
}
