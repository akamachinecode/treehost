import { useEffect, useState } from "react";

/** The time in seconds, moving on every few seconds so "4 min ago" stays true. */
export function useNow(every = 10): number {
  const [now, setNow] = useState(() => Date.now() / 1000);
  useEffect(() => {
    const t = setInterval(() => setNow(Date.now() / 1000), every * 1000);
    return () => clearInterval(t);
  }, [every]);
  return now;
}
