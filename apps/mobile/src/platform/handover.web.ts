// Gives him a file from the computer. A phone gets its share sheet, where he sends it on or
// saves it; a computer's browser downloads it.

/** `again` means the browser wants a fresh tap before it opens the share sheet. */
export type Handed = 'done' | 'again';

const isPhone = () => window.matchMedia('(pointer: coarse)').matches;

export async function handOver(blob: Blob, name: string): Promise<Handed> {
  const file = new File([blob], name, { type: typeOf(name) });
  if (isPhone() && navigator.canShare?.({ files: [file] })) {
    try {
      await navigator.share({ files: [file] });
      return 'done';
    } catch (e) {
      const why = e instanceof DOMException ? e.name : '';
      // He closed the sheet.
      if (why === 'AbortError') return 'done';
      // Downloading took longer than the tap that asked for it lasts.
      if (why === 'NotAllowedError') return 'again';
    }
  }
  const link = document.createElement('a');
  link.href = URL.createObjectURL(blob);
  link.download = name;
  link.click();
  setTimeout(() => URL.revokeObjectURL(link.href), 60_000);
  return 'done';
}

/** The share sheet offers apps by type, and WhatsApp takes a PDF only when it says it is one. */
const TYPES: Record<string, string> = {
  pdf: 'application/pdf',
  png: 'image/png',
  jpg: 'image/jpeg',
  jpeg: 'image/jpeg',
  webp: 'image/webp',
  gif: 'image/gif',
  mp4: 'video/mp4',
  mov: 'video/quicktime',
  mp3: 'audio/mpeg',
  txt: 'text/plain',
  md: 'text/plain',
  csv: 'text/csv',
  zip: 'application/zip',
  docx: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
  xlsx: 'application/vnd.openxmlformats-officedocument.spreadsheetml.sheet',
  pptx: 'application/vnd.openxmlformats-officedocument.presentationml.presentation',
};

const typeOf = (name: string) => TYPES[name.split('.').pop()?.toLowerCase() ?? ''] ?? 'application/octet-stream';
