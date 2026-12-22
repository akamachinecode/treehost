import { useState } from "react";
import { api } from "../api/client";
import { initials } from "../lib/format";

/** Whether an icon is only white, made for a dark tab. */
function isWhite(img: HTMLImageElement): boolean {
  const canvas = document.createElement("canvas");
  canvas.width = canvas.height = 24;
  const c = canvas.getContext("2d");
  if (!c) return false;
  c.drawImage(img, 0, 0, 24, 24);
  const px = c.getImageData(0, 0, 24, 24).data;
  let seen = 0;
  for (let i = 0; i < px.length; i += 4) {
    if (px[i + 3] < 128) continue;
    if (Math.min(px[i], px[i + 1], px[i + 2]) < 235) return false;
    seen++;
  }
  return seen > 0 && seen < 24 * 24 * 0.9;
}

interface Props {
  id: string;
  label: string;
  size?: "big" | "small";
}

/** A project's own icon (its favicon or logo), else its initials (ADR-0003). */
export function ProjectIcon(props: Props) {
  // Another project starts over: one without an icon says nothing of the next.
  return <Tile key={props.id} {...props} />;
}

function Tile({ id, label, size }: Props) {
  const [failed, setFailed] = useState(false);
  const [light, setLight] = useState(false);
  return (
    <span className={`icon-tile${size ? ` ${size}` : ""}${light && !failed ? " on-dark" : ""}`} aria-hidden="true">
      {failed ? initials(label) : <img src={api.iconUrl(id)} alt="" onLoad={(e) => setLight(isWhite(e.currentTarget))} onError={() => setFailed(true)} />}
    </span>
  );
}
