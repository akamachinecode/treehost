import { useState } from "react";
import { api } from "../api/client";
import { initials } from "../lib/format";

/** A project's own icon (its favicon or logo), else its initials (ADR-0003). */
export function ProjectIcon({ id, label, big = false }: { id: string; label: string; big?: boolean }) {
  const [failed, setFailed] = useState(false);
  return (
    <span className={`icon-tile${big ? " big" : ""}`} aria-hidden="true">
      {failed ? initials(label) : <img src={api.iconUrl(id)} alt="" onError={() => setFailed(true)} />}
    </span>
  );
}
