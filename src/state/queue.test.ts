import { describe, expect, it } from "vitest";
import { JobQueue } from "./queue";

const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));

describe("JobQueue", () => {
  it("runs jobs in order, one at a time", async () => {
    const log: string[] = [];
    const queue = new JobQueue(() => {});
    const job = (name: string, ms: number) => async () => {
      log.push(`${name}+`);
      await wait(ms);
      log.push(`${name}-`);
    };
    await Promise.all([queue.push(job("a", 8)), queue.push(job("b", 1))]);
    expect(log).toEqual(["a+", "a-", "b+", "b-"]);
  });

  it("keeps only the latest waiting job of a drag", async () => {
    const seen: number[] = [];
    const queue = new JobQueue(() => {});
    await Promise.all(
      [1, 2, 3, 4].map((n) =>
        queue.push(async () => {
          await wait(2);
          seen.push(n);
        }, "drag"),
      ),
    );
    expect(seen).toEqual([1, 4]);
  });

  it("does not merge across a different job", async () => {
    const seen: string[] = [];
    const queue = new JobQueue(() => {});
    const add = (name: string, key: string | null) => queue.push(async () => void seen.push(name), key);
    await Promise.all([add("first", null), add("drag 1", "drag"), add("release", null), add("drag 2", "drag")]);
    expect(seen).toEqual(["first", "drag 1", "release", "drag 2"]);
  });

  it("continues after a failure", async () => {
    const errors: unknown[] = [];
    const queue = new JobQueue((e) => errors.push(e));
    let ran = false;
    await queue.push(() => Promise.reject(new Error("no")));
    await queue.push(async () => void (ran = true));
    expect(errors).toHaveLength(1);
    expect(ran).toBe(true);
  });
});
