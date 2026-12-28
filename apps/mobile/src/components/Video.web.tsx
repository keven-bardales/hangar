import { createElement } from 'react';

/** A video with the browser's own controls, played in place. */
export function Video({ url, still }: { url: string; still?: boolean }) {
  return createElement('video', {
    // Safari draws no first frame until it is asked for a moment of it.
    src: still ? url + '#t=0.1' : url,
    controls: !still,
    playsInline: true,
    muted: still,
    preload: 'metadata',
    style: { width: '100%', height: '100%', objectFit: still ? 'cover' : 'contain', pointerEvents: still ? 'none' : 'auto' },
  });
}
