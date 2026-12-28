// The native builds have no share sheet for a file yet; `Downloads` opens its address instead.
export type Handed = 'done' | 'again';

export async function handOver(_blob: Blob, _name: string): Promise<Handed> {
  return 'done';
}
