/**
 * Runs the assistant's Python in this browser, in an isolated iframe
 * (`static/python-sandbox.html`): it can't reach the app, the user's session or
 * the network. Nothing is downloaded until the first run; after that the
 * browser keeps Python and its libraries cached.
 */

export type PythonResult = { ok: boolean; output: string; images: string[] };

/** Time for the code itself, and for downloading Python and libraries first. */
const RUN_MS = 60_000;
const LOAD_MS = 110_000;
/** Stay under the server's body limit; base64 included. */
const MAX_IMAGES_CHARS = 3_800_000;

const failed = (output: string): PythonResult => ({ ok: false, output, images: [] });

export class PythonSandbox {
  #frame: HTMLIFrameElement | null = null;
  #ready: Promise<void> | null = null;
  /** Calls run one after the other, sharing variables. */
  #queue: Promise<unknown> = Promise.resolve();
  #nextId = 0;

  run(code: string): Promise<PythonResult> {
    const result = this.#queue.then(() => this.#runNow(code));
    this.#queue = result;
    return result;
  }

  /** Forget everything; the next run starts fresh. */
  dispose() {
    this.#frame?.remove();
    this.#frame = null;
    this.#ready = null;
  }

  #open(): Promise<void> {
    if (this.#ready) return this.#ready;
    const frame = document.createElement('iframe');
    // No `allow-same-origin`: that is what keeps the code away from the app.
    frame.setAttribute('sandbox', 'allow-scripts');
    frame.src = '/python-sandbox.html';
    frame.hidden = true;
    this.#frame = frame;
    this.#ready = new Promise((resolve) => {
      const onReady = (e: MessageEvent) => {
        if (e.source !== frame.contentWindow || e.data?.type !== 'ready') return;
        window.removeEventListener('message', onReady);
        resolve();
      };
      window.addEventListener('message', onReady);
    });
    document.body.append(frame);
    return this.#ready;
  }

  #runNow(code: string): Promise<PythonResult> {
    const id = ++this.#nextId;
    return new Promise((resolve) => {
      let timer: ReturnType<typeof setTimeout>;
      const finish = (result: PythonResult, reset = false) => {
        clearTimeout(timer);
        window.removeEventListener('message', onMessage);
        // A stuck or crashed worker is thrown away, with its variables.
        if (reset) this.#frame?.contentWindow?.postMessage({ type: 'reset' }, '*');
        resolve(result);
      };
      const onMessage = (e: MessageEvent) => {
        if (!this.#frame || e.source !== this.#frame.contentWindow) return;
        if (e.data?.type === 'crashed') {
          finish(failed(`Python could not start in this browser: ${e.data.output}`), true);
        } else if (e.data?.id !== id) {
          return;
        } else if (e.data.type === 'started') {
          clearTimeout(timer);
          timer = setTimeout(
            () => finish(failed('Stopped after 60 seconds. Variables were lost.'), true),
            RUN_MS,
          );
        } else if (e.data.type === 'done') {
          finish({
            ok: e.data.ok === true,
            output: String(e.data.output),
            images: fitImages(e.data.images),
          });
        }
      };
      window.addEventListener('message', onMessage);
      timer = setTimeout(
        () => finish(failed('Python took too long to download on this connection.'), true),
        LOAD_MS,
      );
      void this.#open().then(() =>
        this.#frame?.contentWindow?.postMessage({ type: 'run', id, code }, '*'),
      );
    });
  }
}

/** PNG figures only, as many as fit in one request. */
function fitImages(images: unknown): string[] {
  if (!Array.isArray(images)) return [];
  let total = 0;
  return images.filter((url): url is string => {
    if (typeof url !== 'string' || !url.startsWith('data:image/png;base64,')) return false;
    total += url.length;
    return total <= MAX_IMAGES_CHARS;
  });
}
