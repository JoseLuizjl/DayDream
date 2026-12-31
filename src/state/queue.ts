/**
 * Runs jobs one at a time, in order. A job with a key replaces a waiting job
 * with the same key, so a fast drag never builds up a backlog.
 */
export class JobQueue {
  private readonly waiting: { key: string | null; run: () => Promise<void>; done: () => void }[] = [];
  private busy = false;

  constructor(private readonly fail: (error: unknown) => void) {}

  push(run: () => Promise<void>, key: string | null = null): Promise<void> {
    return new Promise((done) => {
      const last = this.waiting[this.waiting.length - 1];
      if (key !== null && last?.key === key) {
        const skipped = last.done;
        last.run = run;
        last.done = () => {
          skipped();
          done();
        };
      } else {
        this.waiting.push({ key, run, done });
      }
      void this.drain();
    });
  }

  private async drain() {
    if (this.busy) return;
    this.busy = true;
    for (let job = this.waiting.shift(); job; job = this.waiting.shift()) {
      try {
        await job.run();
      } catch (error) {
        this.fail(error);
      }
      job.done();
    }
    this.busy = false;
  }
}
