/** The last `most` things put in, dropping the one that has gone unused the longest. */
export class Recent<T> {
  private held = new Map<string, T>();
  constructor(private most: number) {}

  get(key: string): T | undefined {
    const found = this.held.get(key);
    if (found !== undefined) this.set(key, found);
    return found;
  }

  set(key: string, value: T) {
    this.held.delete(key);
    this.held.set(key, value);
    if (this.held.size > this.most) this.held.delete(this.held.keys().next().value as string);
  }

  clear() {
    this.held.clear();
  }
}
