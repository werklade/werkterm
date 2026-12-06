export function formatLineTime(date: Date): string {
  return [date.getHours(), date.getMinutes(), date.getSeconds()]
    .map((part) => String(part).padStart(2, "0"))
    .join(":");
}

export class LineTimes<H> {
  private readonly times = new Map<H, number>();
  private readonly maxSize: number;

  constructor(maxSize = 20000) {
    this.maxSize = maxSize >= 0 ? Math.floor(maxSize) : 0;
  }

  record(handle: H, time: number): void {
    if (this.times.has(handle)) return;

    this.times.set(handle, time);
    if (this.times.size > this.maxSize) {
      const oldest = this.times.keys().next();
      if (!oldest.done) this.times.delete(oldest.value);
    }
  }

  get(handle: H): number | undefined {
    return this.times.get(handle);
  }

  forget(handle: H): void {
    this.times.delete(handle);
  }

  get size(): number {
    return this.times.size;
  }
}
