import { createSignal, onCleanup } from "solid-js";

/** True once the element has come close to the viewport (it never goes back to false, so a
 * file that was fetched is not requested again). Without IntersectionObserver it is true. */
export function createVisible(margin = "200px"): [() => boolean, (el: Element) => void] {
  const [visible, setVisible] = createSignal(typeof IntersectionObserver === "undefined");
  let observer: IntersectionObserver | undefined;
  const ref = (el: Element) => {
    if (typeof IntersectionObserver === "undefined") return;
    observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting)) {
          setVisible(true);
          observer?.disconnect();
        }
      },
      { rootMargin: margin },
    );
    observer.observe(el);
  };
  onCleanup(() => observer?.disconnect());
  return [visible, ref];
}

/** Tracks whether the element is on screen right now (for pausing loops that left the view). */
export function createOnScreen(): [() => boolean, (el: Element) => void] {
  const [on, setOn] = createSignal(typeof IntersectionObserver === "undefined");
  let observer: IntersectionObserver | undefined;
  const ref = (el: Element) => {
    if (typeof IntersectionObserver === "undefined") return;
    observer = new IntersectionObserver((entries) => setOn(entries.some((e) => e.isIntersecting)), { threshold: 0.25 });
    observer.observe(el);
  };
  onCleanup(() => observer?.disconnect());
  return [on, ref];
}
