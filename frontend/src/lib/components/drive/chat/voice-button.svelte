<script lang="ts">
  /**
   * Mic button: click to record, click again to transcribe into the message
   * box (and send it, when "Auto-send" is on). A live waveform shows the mic
   * is capturing. Esc or ✕ discards. Hidden when the browser can't record.
   */
  import { Checkbox } from '$lib/components/ui/checkbox';
  import * as InputGroup from '$lib/components/ui/input-group';
  import { transcribeVoice } from '$lib/drive-api';
  import LoaderCircleIcon from '@lucide/svelte/icons/loader-circle';
  import MicIcon from '@lucide/svelte/icons/mic';
  import XIcon from '@lucide/svelte/icons/x';
  import { onDestroy, onMount } from 'svelte';
  import { toast } from 'svelte-sonner';

  let {
    ontranscript,
    disabled = false,
    recording = $bindable(false),
  }: {
    /** `send`: the user wants the message sent right away. */
    ontranscript: (text: string, send: boolean) => void;
    disabled?: boolean;
    /** True while the mic is capturing (the waveform takes the bar's width). */
    recording?: boolean;
  } = $props();

  const AUTO_SEND_KEY = 'drive.voice.autoSend';
  /** Send the transcript as soon as it arrives. Default on; remembered per browser. */
  let autoSend = $state(true);

  /** Auto-stop so the upload stays well under the server's size cap. */
  const MAX_SECONDS = 300;
  /** Shorter clips are almost always accidental taps (models invent text for silence). */
  const MIN_MS = 600;
  /** Opus first: smallest files. Safari only records MP4/AAC. */
  const MIME_TYPES = ['audio/webm;codecs=opus', 'audio/ogg;codecs=opus', 'audio/webm', 'audio/mp4'];

  // Checked after mount so server and first client render match.
  let supported = $state(false);
  onMount(() => {
    supported = typeof MediaRecorder !== 'undefined' && !!navigator.mediaDevices?.getUserMedia;
    try {
      autoSend = localStorage.getItem(AUTO_SEND_KEY) !== 'false';
    } catch {
      // Storage blocked: keep the default.
    }
  });

  function setAutoSend(value: boolean) {
    autoSend = value;
    try {
      localStorage.setItem(AUTO_SEND_KEY, String(value));
    } catch {
      // Storage blocked: the choice lasts for this page only.
    }
  }

  let status = $state<'idle' | 'starting' | 'recording' | 'transcribing'>('idle');
  let seconds = $state(0);
  let recorder: MediaRecorder | null = null;
  let stream: MediaStream | null = null;
  let timer: ReturnType<typeof setInterval> | undefined;
  let startedAt = 0;
  let discard = false;

  // Waveform: mic level sampled ~25×/s, newest bar on the right.
  const SAMPLE_MS = 40;
  const BAR = 2;
  const GAP = 2;
  let canvas = $state<HTMLCanvasElement | null>(null);
  let audioCtx: AudioContext | null = null;
  let analyser: AnalyserNode | null = null;
  let frame = 0;
  let levels: number[] = [];
  let lastSample = 0;

  $effect(() => {
    recording = status === 'recording';
  });

  function startMeter(source: MediaStream) {
    try {
      audioCtx = new AudioContext();
      void audioCtx.resume();
      analyser = audioCtx.createAnalyser();
      analyser.fftSize = 1024;
      audioCtx.createMediaStreamSource(source).connect(analyser);
    } catch {
      // No Web Audio: record without the meter.
      analyser = null;
      return;
    }
    const data = new Uint8Array(analyser.fftSize);
    levels = [];
    lastSample = 0;
    const tick = (now: number) => {
      frame = requestAnimationFrame(tick);
      if (!analyser || now - lastSample < SAMPLE_MS) return;
      lastSample = now;
      analyser.getByteTimeDomainData(data);
      let sum = 0;
      for (const v of data) sum += ((v - 128) / 128) ** 2;
      // sqrt lifts quiet speech so the bars move without shouting.
      levels.push(Math.min(1, Math.sqrt(Math.sqrt(sum / data.length)) * 1.7));
      if (levels.length > 600) levels.splice(0, levels.length - 600);
      draw();
    };
    frame = requestAnimationFrame(tick);
  }

  function draw() {
    if (!canvas) return;
    const dpr = window.devicePixelRatio || 1;
    const width = canvas.clientWidth;
    const height = canvas.clientHeight;
    if (canvas.width !== Math.round(width * dpr) || canvas.height !== Math.round(height * dpr)) {
      canvas.width = Math.round(width * dpr);
      canvas.height = Math.round(height * dpr);
    }
    const ctx = canvas.getContext('2d');
    if (!ctx) return;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, width, height);
    ctx.fillStyle = getComputedStyle(canvas).color;
    const count = Math.floor((width + GAP) / (BAR + GAP));
    const shown = levels.slice(-count);
    const offset = width - shown.length * (BAR + GAP) + GAP;
    shown.forEach((level, i) => {
      const h = Math.max(2, level * height);
      // Older bars fade toward the left.
      ctx.globalAlpha = 0.35 + 0.65 * ((i + count - shown.length) / count);
      ctx.beginPath();
      ctx.roundRect(offset + i * (BAR + GAP), (height - h) / 2, BAR, h, 1);
      ctx.fill();
    });
    ctx.globalAlpha = 1;
  }

  function stopMeter() {
    cancelAnimationFrame(frame);
    analyser = null;
    void audioCtx?.close().catch(() => {});
    audioCtx = null;
  }

  const stopLabel = $derived(autoSend ? 'Stop and send' : 'Stop and transcribe');
  const clock = $derived(`${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, '0')}`);

  function releaseMic() {
    clearInterval(timer);
    stopMeter();
    stream?.getTracks().forEach((track) => track.stop());
    stream = null;
    recorder = null;
  }

  async function start() {
    status = 'starting';
    try {
      stream = await navigator.mediaDevices.getUserMedia({ audio: true });
    } catch (error) {
      status = 'idle';
      const denied = error instanceof DOMException && error.name === 'NotAllowedError';
      toast.error(denied ? 'Microphone access is blocked' : 'Could not start the microphone', {
        description: denied
          ? 'Allow the microphone for this site in your browser settings.'
          : undefined,
      });
      return;
    }
    const mimeType = MIME_TYPES.find((type) => MediaRecorder.isTypeSupported(type));
    const rec = new MediaRecorder(stream, mimeType ? { mimeType } : undefined);
    const chunks: Blob[] = [];
    rec.ondataavailable = (event) => {
      if (event.data.size > 0) chunks.push(event.data);
    };
    rec.onstop = () => {
      const tooShort = Date.now() - startedAt < MIN_MS;
      releaseMic();
      if (discard || tooShort || chunks.length === 0) {
        status = 'idle';
        return;
      }
      void send(new Blob(chunks, { type: rec.mimeType || mimeType || 'audio/webm' }));
    };
    recorder = rec;
    discard = false;
    seconds = 0;
    startedAt = Date.now();
    rec.start();
    status = 'recording';
    startMeter(stream);
    timer = setInterval(() => {
      seconds = Math.floor((Date.now() - startedAt) / 1000);
      if (seconds >= MAX_SECONDS) stop();
    }, 250);
  }

  function stop(cancel = false) {
    discard = cancel;
    if (recorder?.state === 'recording') recorder.stop();
  }

  async function send(audio: Blob) {
    status = 'transcribing';
    try {
      const text = await transcribeVoice(audio);
      if (text) ontranscript(text, autoSend);
      else toast.info("Didn't catch that", { description: 'No speech was heard. Try again.' });
    } catch (error) {
      toast.error('Could not transcribe', {
        description: error instanceof Error ? error.message : undefined,
      });
    } finally {
      status = 'idle';
    }
  }

  onDestroy(() => {
    discard = true;
    if (recorder?.state === 'recording') recorder.stop();
    releaseMic();
  });
</script>

<svelte:window
  onkeydown={(event) => {
    if (status === 'recording' && event.key === 'Escape') {
      event.preventDefault();
      stop(true);
    }
  }}
/>

{#if supported}
  {#if status === 'recording'}
    <canvas bind:this={canvas} class="h-7 min-w-12 flex-1 text-foreground/70" aria-hidden="true"
    ></canvas>
    <span
      class="flex shrink-0 items-center gap-1.5 px-1 text-xs text-muted-foreground tabular-nums"
      aria-live="polite"
    >
      <span class="size-2 animate-pulse rounded-full bg-red-500"></span>
      {clock}
    </span>
    <label
      class="flex shrink-0 cursor-pointer items-center gap-1.5 rounded-md px-1.5 py-1 text-xs text-muted-foreground select-none hover:text-foreground"
      title="Send the message as soon as it's transcribed"
    >
      <Checkbox checked={autoSend} onCheckedChange={(value) => setAutoSend(value)} />
      Auto-send
    </label>
    <InputGroup.Button
      variant="ghost"
      size="icon-sm"
      class="rounded-full"
      aria-label="Discard recording"
      title="Discard (Esc)"
      onclick={() => stop(true)}
    >
      <XIcon />
    </InputGroup.Button>
  {/if}
  <InputGroup.Button
    variant={status === 'recording' ? 'destructive' : 'ghost'}
    size="icon-sm"
    class="rounded-full"
    disabled={disabled || status === 'starting' || status === 'transcribing'}
    aria-label={status === 'recording' ? stopLabel : 'Voice input'}
    aria-pressed={status === 'recording'}
    title={status === 'recording'
      ? stopLabel
      : status === 'transcribing'
        ? 'Transcribing…'
        : 'Voice input (Hindi or English)'}
    onclick={() => (status === 'recording' ? stop() : start())}
  >
    {#if status === 'transcribing' || status === 'starting'}
      <LoaderCircleIcon class="animate-spin" />
    {:else}
      <MicIcon />
    {/if}
  </InputGroup.Button>
{/if}
