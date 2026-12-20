// The page side of the engine worker (engine.worker.ts): every export of off42-wasm becomes an async call.
// The page keeps open files for later conversions. Transfer only disposable buffers and byte results.

import wasmUrl from './wasm/off42_wasm_bg.wasm?url';

type Pending = { resolve: (value: never) => void; reject: (error: Error) => void };
export type Progress = { loaded: number; total: number };

let worker: Worker | undefined;
let cancelStartup: ((error: Error) => void) | undefined;
let nextId = 1;
const pending = new Map<number, Pending>();
let started: Promise<string>;
let generation = 0;

/** Counts engine starts: fonts registered with an engine that was replaced must be registered again. */
export const engineGeneration = () => generation;

function stopEngine(error: Error) {
  worker?.terminate();
  worker = undefined;
  cancelStartup?.(error);
  cancelStartup = undefined;
  for (const call of pending.values()) call.reject(error);
  pending.clear();
}

function spawn(onProgress: (progress: Progress) => void): Promise<string> {
  generation++;
  const active = new Worker(new URL('./engine.worker.ts', import.meta.url), { type: 'module' });
  worker = active;
  return new Promise((resolve, reject) => {
    cancelStartup = reject;
    active.addEventListener('message', (event) => {
      if (worker !== active) return;
      const data = event.data;
      if (data.progress) onProgress(data.progress);
      else if (data.ready) { cancelStartup = undefined; resolve(data.ready); }
      else if (data.failed) reject(new Error(data.failed));
      else {
        const call = pending.get(data.id);
        if (!call) return;
        pending.delete(data.id);
        if ('error' in data) call.reject(new Error(data.error));
        else call.resolve(data.result as never);
      }
    });
    active.addEventListener('error', (event) => {
      const error = new Error(event.message || 'worker error');
      if (worker === active) stopEngine(error);
      reject(error);
    });
    active.postMessage({ wasm: new URL(wasmUrl, location.href).href });
  });
}

/** Starts the worker and resolves to the engine version once the wasm module is compiled. */
export function startEngine(onProgress: (progress: Progress) => void): Promise<string> {
  try {
    stopEngine(new Error('engine restarted'));
    started = spawn(onProgress);
  } catch (error) {
    started = Promise.reject(error);
  }
  return started;
}

/** Calls an export of off42-wasm in the worker. */
export function call<T>(name: string, ...args: unknown[]): Promise<T> {
  return dispatch<T>(name, args, []);
}

/** Give up ownership of all input byte arrays in this call. Only for fresh, single-use buffers. */
export function callTransferring<T>(name: string, ...args: unknown[]): Promise<T> {
  const buffers = new Set<ArrayBuffer>();
  for (const arg of args) {
    if (arg instanceof Uint8Array && arg.buffer instanceof ArrayBuffer &&
        arg.byteOffset === 0 && arg.byteLength === arg.buffer.byteLength) buffers.add(arg.buffer);
  }
  return dispatch<T>(name, args, [...buffers]);
}

async function dispatch<T>(name: string, args: unknown[], transfer: Transferable[]): Promise<T> {
  const active = worker;
  await started;
  if (!active || active !== worker) throw new Error('engine restarted');
  const id = nextId++;
  const result = new Promise<T>((resolve, reject) => {
    pending.set(id, { resolve: resolve as (value: never) => void, reject });
  });
  try {
    active.postMessage({ id, name, args }, transfer);
    return await result;
  } catch (error) {
    // The engine is built with panic=abort: after a trap its memory may be inconsistent, so start a fresh one.
    pending.delete(id);
    if (worker === active && /unreachable|RuntimeError/i.test((error as Error).message)) {
      stopEngine(new Error('engine restarted'));
      started = spawn(() => {});
    }
    throw error;
  }
}

export const json = async <T>(name: string, ...args: unknown[]): Promise<T> => JSON.parse(await call<string>(name, ...args));
