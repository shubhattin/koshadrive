<script lang="ts">
  /**
   * Living product demo: cycles cleanly through real Koshadrive workflows
   * (cited document answers, OCR on photos, browser Python charts, hybrid search).
   *
   * Renders the complete final state of the active scene during SSR and when
   * prefers-reduced-motion is on, so the page reads fully without JS.
   */
  import BrandMark from '$lib/components/brand-mark.svelte';
  import { cn } from '$lib/utils';
  import ChartColumnIcon from '@lucide/svelte/icons/chart-column';
  import CheckIcon from '@lucide/svelte/icons/check';
  import FileTextIcon from '@lucide/svelte/icons/file-text';
  import FolderIcon from '@lucide/svelte/icons/folder';
  import PauseIcon from '@lucide/svelte/icons/pause';
  import PlayIcon from '@lucide/svelte/icons/play';
  import RotateCcwIcon from '@lucide/svelte/icons/rotate-ccw';
  import ScanTextIcon from '@lucide/svelte/icons/scan-text';
  import SearchIcon from '@lucide/svelte/icons/search';
  import TerminalIcon from '@lucide/svelte/icons/terminal';
  import { onMount } from 'svelte';

  type SceneId = 'citations' | 'ocr' | 'python' | 'search';

  type DocLine = {
    text: string;
    citation?: number;
  };

  type AnswerSegment = {
    text: string;
    cite?: number;
  };

  type ChartBar = {
    label: string;
    value: number;
    formatted: string;
    pct: number;
  };

  type SearchHit = {
    file: string;
    meta: string;
    matchType: 'Meaning' | 'Related term' | 'OCR';
    before: string;
    matched: string;
    after: string;
  };

  type Scene = {
    id: SceneId;
    tab: string;
    shortTab: string;
    folder: string;
    question: string;
    status: string;
    answer: AnswerSegment[];
    sourceFile: string;
    sourcePage: string;
    docKind?: 'typed' | 'scan';
    docHeading?: string;
    docLines?: DocLine[];
    codeSnippet?: string[];
    chartTitle?: string;
    chartTotal?: string;
    chartBars?: ChartBar[];
    searchQuery?: string;
    expandedTerms?: string[];
    searchHits?: SearchHit[];
  };

  const SCENES: Scene[] = [
    {
      id: 'citations',
      tab: 'Ask with citations',
      shortTab: 'Citations',
      folder: 'Apartment',
      question: 'Can I leave the flat before the lease ends?',
      status: 'Checked 4 files in Apartment',
      answer: [
        {
          text: 'Yes. After the first six months, you can end the tenancy by giving two months’ written notice. ',
          cite: 1,
        },
        {
          text: 'Your security deposit must be refunded within 30 days of moving out.',
          cite: 2,
        },
      ],
      sourceFile: 'Flat 4B lease.pdf',
      sourcePage: 'page 7',
      docKind: 'typed',
      docHeading: '9. Ending the tenancy',
      docLines: [
        {
          text: '9.1 The tenancy runs for the term stated in clause 2 unless ended earlier under this clause.',
        },
        {
          text: '9.2 After the first six months, the Tenant may end the tenancy by giving the Landlord two months’ notice in writing.',
          citation: 1,
        },
        {
          text: '9.3 The Landlord shall refund the deposit within 30 days of the Tenant vacating the property, less any deductions under clause 6.',
          citation: 2,
        },
        {
          text: '9.4 Keys must be returned on or before the final day.',
        },
      ],
    },
    {
      id: 'ocr',
      tab: 'Read scans & photos',
      shortTab: 'OCR',
      folder: 'Home appliances',
      question: 'Is the fridge compressor still under warranty?',
      status: 'Matched OCR text from IMG_2291.jpg',
      answer: [
        {
          text: 'Yes, until 14 March 2034. The stamped purchase date is 14 March 2024 ',
          cite: 1,
        },
        {
          text: 'and the compressor carries a 10-year warranty from that date.',
          cite: 2,
        },
      ],
      sourceFile: 'IMG_2291.jpg',
      sourcePage: 'read from photo',
      docKind: 'scan',
      docHeading: 'WARRANTY CARD',
      docLines: [
        { text: 'Model RF-310 · Serial 88-20417' },
        { text: 'Date of purchase: 14 MAR 2024', citation: 1 },
        { text: 'Complete unit: 1 year' },
        { text: 'Compressor: 10 years from date of purchase', citation: 2 },
        { text: 'Keep this card with the original bill.' },
      ],
    },
    {
      id: 'python',
      tab: 'Python & charts',
      shortTab: 'Python',
      folder: 'Utility bills',
      question: 'Add up our Q1 utility bills and plot each month',
      status: 'Ran Python locally in your browser (Pyodide)',
      answer: [
        {
          text: 'Total Q1 spend is ₹14,820 across three bills: Jan ₹5,190, Feb ₹5,020, and Mar ₹4,610. ',
          cite: 1,
        },
        {
          text: 'Monthly average is ₹4,940, down 11.2% from January to March.',
        },
      ],
      sourceFile: 'Bills Q1 2026',
      sourcePage: '3 PDF bills',
      codeSnippet: [
        'totals = df.groupby("month")["inr"].sum()',
        'print(f"Total: {totals.sum():,}")',
        'totals.plot(kind="bar", color="#5a3a9e")',
      ],
      chartTitle: 'Q1 utility bills (INR)',
      chartTotal: '₹14,820',
      chartBars: [
        { label: 'Jan', value: 5190, formatted: '₹5,190', pct: 100 },
        { label: 'Feb', value: 5020, formatted: '₹5,020', pct: 96.7 },
        { label: 'Mar', value: 4610, formatted: '₹4,610', pct: 88.8 },
      ],
    },
    {
      id: 'search',
      tab: 'Search by meaning',
      shortTab: 'Search',
      folder: 'All folders',
      question: 'japan',
      status: 'Hybrid search: meaning + exact words + related terms',
      answer: [
        {
          text: 'Short searches expand to related terms automatically, so “japan” finds your itinerary that only mentions Tokyo and Kyoto.',
        },
      ],
      sourceFile: '3 matching pages',
      sourcePage: 'hybrid ranking',
      searchQuery: 'japan',
      expandedTerms: ['Tokyo', 'Kyoto', 'Shinkansen'],
      searchHits: [
        {
          file: 'Trip itinerary.pdf',
          meta: 'page 2',
          matchType: 'Related term',
          before: '08:30 Board the morning ',
          matched: 'Shinkansen from Tokyo Station to Kyoto',
          after: ', Platform 16.',
        },
        {
          file: 'Rail pass receipt.jpg',
          meta: 'OCR photo',
          matchType: 'OCR',
          before: 'Ticket counter, ',
          matched: 'Shinjuku',
          after: ' · 7-day regional pass confirmed.',
        },
        {
          file: 'Packing checklist.txt',
          meta: 'line 14',
          matchType: 'Meaning',
          before: 'Two-pin ',
          matched: 'Type A adapter, IC transit card',
          after: ', pocket Wi-Fi voucher.',
        },
      ],
    },
  ];

  const AUTO_ADVANCE_MS = 7200;

  let activeIndex = $state(0);
  let activeCitation = $state<number | null>(null);
  let pulsingCitation = $state<number | null>(null);
  let reducedMotion = $state(false);
  let autoPlay = $state(true);
  let hovered = $state(false);
  let focusWithin = $state(false);

  // Animation states: initialized to the full completed state for SSR/no-JS.
  let questionVisibleChars = $state(SCENES[0].question.length);
  let statusVisible = $state(true);
  let answerVisibleWords = $state(999);
  let stageReady = $state(true);
  let scanningOcr = $state(false);
  let progressPct = $state(0);

  const scene = $derived(SCENES[activeIndex]);
  const fullAnswerText = $derived(scene.answer.map((s) => s.text).join(''));
  const totalAnswerWords = $derived(fullAnswerText.trim().split(/\s+/).length);

  let timers: number[] = [];
  let rafId = 0;
  let cycleElapsed = 0;

  function clearTimers() {
    for (const id of timers) window.clearTimeout(id);
    timers = [];
    if (rafId) {
      window.cancelAnimationFrame(rafId);
      rafId = 0;
    }
  }

  function later(ms: number, fn: () => void) {
    const id = window.setTimeout(fn, ms);
    timers.push(id);
  }

  function showCompleted(idx: number) {
    const target = SCENES[idx];
    questionVisibleChars = target.question.length;
    statusVisible = true;
    answerVisibleWords = 999;
    stageReady = true;
    scanningOcr = false;
    activeCitation = null;
    pulsingCitation = null;
  }

  function pulseCitation(num: number) {
    activeCitation = num;
    if (reducedMotion) return;
    pulsingCitation = null;
    window.requestAnimationFrame(() => {
      pulsingCitation = num;
    });
    later(1200, () => {
      if (pulsingCitation === num) pulsingCitation = null;
    });
  }

  function playScene(idx: number, animate: boolean) {
    clearTimers();
    activeIndex = idx;
    activeCitation = null;
    pulsingCitation = null;
    progressPct = 0;
    cycleElapsed = 0;

    if (!animate || reducedMotion) {
      showCompleted(idx);
      return;
    }

    const target = SCENES[idx];
    const qLen = target.question.length;
    const words = target.answer
      .map((s) => s.text)
      .join('')
      .trim()
      .split(/\s+/).length;

    questionVisibleChars = 0;
    statusVisible = false;
    answerVisibleWords = 0;
    stageReady = false;
    scanningOcr = target.id === 'ocr';

    // 1. Type the question quickly (~420ms)
    const typeDuration = Math.min(440, Math.max(220, qLen * 11));
    const startTime = performance.now();

    const stepType = (now: number) => {
      const t = Math.min(1, (now - startTime) / typeDuration);
      questionVisibleChars = Math.max(1, Math.round(t * qLen));
      if (t < 1) {
        rafId = window.requestAnimationFrame(stepType);
      } else {
        statusVisible = true;
        // 2. Stream the answer (~620ms)
        later(140, () => {
          const streamStart = performance.now();
          const streamDuration = Math.min(720, Math.max(360, words * 22));
          const stepStream = (tNow: number) => {
            const p = Math.min(1, (tNow - streamStart) / streamDuration);
            answerVisibleWords = Math.max(1, Math.round(p * words));
            if (p < 1) {
              rafId = window.requestAnimationFrame(stepStream);
            } else {
              answerVisibleWords = 999;
              stageReady = true;
              scanningOcr = false;
              if (target.id === 'citations' || target.id === 'ocr') {
                later(120, () => pulseCitation(1));
              }
            }
          };
          rafId = window.requestAnimationFrame(stepStream);
        });
      }
    };

    rafId = window.requestAnimationFrame(stepType);
  }

  function selectScene(idx: number) {
    autoPlay = false;
    playScene(idx, true);
  }

  function replayCurrent() {
    playScene(activeIndex, true);
  }

  function toggleAutoPlay() {
    autoPlay = !autoPlay;
    if (!autoPlay) {
      progressPct = 0;
    }
  }

  function getVisibleSegments(segments: AnswerSegment[], maxWords: number) {
    if (maxWords >= 999) {
      return segments.map((seg) => ({
        text: seg.text,
        cite: seg.cite,
        showCite: Boolean(seg.cite),
      }));
    }
    let remaining = maxWords;
    return segments.map((seg) => {
      if (remaining <= 0) {
        return { text: '', cite: seg.cite, showCite: false };
      }
      const tokens = seg.text.split(/(\s+)/);
      let out = '';
      let wordCount = 0;
      for (const token of tokens) {
        if (token.trim().length > 0) {
          if (wordCount >= remaining) break;
          wordCount += 1;
        }
        out += token;
      }
      const totalSegWords = seg.text.trim().split(/\s+/).length;
      const done = remaining >= totalSegWords;
      remaining = Math.max(0, remaining - totalSegWords);
      return { text: out, cite: seg.cite, showCite: Boolean(seg.cite && done) };
    });
  }

  const visibleSegments = $derived(getVisibleSegments(scene.answer, answerVisibleWords));
  const typedQuestion = $derived(scene.question.slice(0, questionVisibleChars));
  const isTyping = $derived(questionVisibleChars < scene.question.length);
  const isStreaming = $derived(answerVisibleWords < totalAnswerWords && answerVisibleWords > 0);

  onMount(() => {
    const mq = window.matchMedia('(prefers-reduced-motion: reduce)');
    reducedMotion = mq.matches;
    const onMqChange = (e: MediaQueryListEvent) => {
      reducedMotion = e.matches;
      if (e.matches) {
        autoPlay = false;
        showCompleted(activeIndex);
      }
    };
    mq.addEventListener('change', onMqChange);

    // Give the initial hero scene a gentle highlight pulse right after mount
    // without blanking out SSR content.
    if (!reducedMotion) {
      later(650, () => pulseCitation(1));
    }

    // Auto-cycle progress loop (pauses on hover, focus, or manual selection).
    let lastTick = performance.now();
    const interval = window.setInterval(() => {
      const now = performance.now();
      const dt = now - lastTick;
      lastTick = now;

      if (!autoPlay || reducedMotion || hovered || focusWithin || document.hidden) {
        return;
      }
      cycleElapsed += dt;
      progressPct = Math.min(100, (cycleElapsed / AUTO_ADVANCE_MS) * 100);
      if (cycleElapsed >= AUTO_ADVANCE_MS) {
        cycleElapsed = 0;
        const next = (activeIndex + 1) % SCENES.length;
        playScene(next, true);
      }
    }, 80);

    return () => {
      clearTimers();
      window.clearInterval(interval);
      mq.removeEventListener('change', onMqChange);
    };
  });
</script>

<div
  role="region"
  aria-label="Interactive product walkthrough"
  class="demo-shell overflow-hidden rounded-2xl border border-border/80 bg-popover shadow-[0_22px_60px_-24px_rgb(47_29_87/0.28)] dark:shadow-[0_22px_60px_-24px_rgb(0_0_0/0.6)]"
  onmouseenter={() => (hovered = true)}
  onmouseleave={() => (hovered = false)}
  onfocusin={() => (focusWithin = true)}
  onfocusout={() => (focusWithin = false)}
>
  <!-- Window bar -->
  <div
    class="flex flex-wrap items-center justify-between gap-2 border-b bg-muted/45 px-3.5 py-2.5 sm:px-5"
  >
    <div class="flex min-w-0 items-center gap-2.5 text-xs text-foreground/70">
      <BrandMark class="size-5 shrink-0" />
      <span class="font-medium text-foreground">Koshadrive</span>
      <span aria-hidden="true" class="text-foreground/35">/</span>
      <span
        class="inline-flex items-center gap-1 truncate rounded-md bg-background/80 px-2 py-0.5 text-foreground/80 ring-1 ring-border/70"
      >
        <FolderIcon class="size-3 shrink-0 text-primary" aria-hidden="true" />
        <span class="truncate">{scene.folder}</span>
      </span>
    </div>

    <div class="flex items-center gap-1">
      <button
        type="button"
        onclick={replayCurrent}
        class="inline-flex cursor-pointer items-center gap-1 rounded-md px-2 py-1 text-xs font-medium text-foreground/70 transition-colors hover:bg-background/80 hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none"
        aria-label="Replay this example"
      >
        <RotateCcwIcon class="size-3.5" aria-hidden="true" />
        <span class="hidden sm:inline">Replay</span>
      </button>
      <button
        type="button"
        onclick={toggleAutoPlay}
        aria-pressed={autoPlay}
        class="inline-flex cursor-pointer items-center gap-1 rounded-md px-2 py-1 text-xs font-medium text-foreground/70 transition-colors hover:bg-background/80 hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none"
        aria-label={autoPlay ? 'Pause automatic preview' : 'Play automatic preview'}
      >
        {#if autoPlay && !reducedMotion}
          <PauseIcon class="size-3.5" aria-hidden="true" />
          <span class="hidden sm:inline">Auto</span>
        {:else}
          <PlayIcon class="size-3.5" aria-hidden="true" />
          <span class="hidden sm:inline">Play</span>
        {/if}
      </button>
    </div>
  </div>

  <!-- Scenario switcher -->
  <div
    class="grid grid-cols-2 gap-1.5 border-b bg-muted/30 p-2 sm:grid-cols-4"
    role="tablist"
    aria-label="Product walkthrough examples"
  >
    {#each SCENES as item, i (item.id)}
      {@const isActive = i === activeIndex}
      <button
        type="button"
        role="tab"
        aria-selected={isActive}
        onclick={() => selectScene(i)}
        class={cn(
          'relative flex cursor-pointer items-center gap-2 overflow-hidden rounded-lg px-3 py-2 text-left text-xs font-medium transition-all outline-none focus-visible:ring-2 focus-visible:ring-ring sm:text-sm',
          isActive
            ? 'bg-popover text-foreground shadow-xs ring-1 ring-border/80'
            : 'text-foreground/70 hover:bg-popover/60 hover:text-foreground',
        )}
      >
        {#if item.id === 'citations'}
          <FileTextIcon
            class={cn('size-4 shrink-0', isActive ? 'text-primary' : 'text-foreground/55')}
            aria-hidden="true"
          />
        {:else if item.id === 'ocr'}
          <ScanTextIcon
            class={cn('size-4 shrink-0', isActive ? 'text-primary' : 'text-foreground/55')}
            aria-hidden="true"
          />
        {:else if item.id === 'python'}
          <ChartColumnIcon
            class={cn('size-4 shrink-0', isActive ? 'text-primary' : 'text-foreground/55')}
            aria-hidden="true"
          />
        {:else}
          <SearchIcon
            class={cn('size-4 shrink-0', isActive ? 'text-primary' : 'text-foreground/55')}
            aria-hidden="true"
          />
        {/if}
        <span class="truncate sm:hidden">{item.shortTab}</span>
        <span class="hidden truncate sm:inline">{item.tab}</span>
        {#if isActive && autoPlay && !reducedMotion}
          <span
            class="pointer-events-none absolute inset-x-0 bottom-0 h-0.5 origin-left bg-primary/80 transition-[transform] duration-75"
            style:transform={`scaleX(${progressPct / 100})`}
            aria-hidden="true"
          ></span>
        {/if}
      </button>
    {/each}
  </div>

  <!-- Workspace split body -->
  <div class="grid min-h-[23rem] md:grid-cols-[5fr_6fr]" aria-live="polite">
    <!-- Left pane: question / search & streamed answer -->
    <div class="flex flex-col gap-4 p-5 sm:p-7">
      {#if scene.id === 'search'}
        <!-- Hybrid search box -->
        <div class="rounded-xl border border-primary/35 bg-background px-3.5 py-2.5 shadow-2xs">
          <div class="flex items-center gap-2.5">
            <SearchIcon class="size-4 shrink-0 text-primary" aria-hidden="true" />
            <div class="relative flex-1 text-base font-medium text-foreground">
              <span class="invisible select-none" aria-hidden="true">{scene.question}</span>
              <span class="absolute inset-0">
                {typedQuestion}{#if isTyping}<span class="demo-caret" aria-hidden="true"
                  ></span>{/if}
              </span>
            </div>
            <span class="rounded bg-primary/10 px-1.5 py-0.5 text-[11px] font-medium text-primary">
              Hybrid
            </span>
          </div>
        </div>

        <!-- Related term expansion pills -->
        <div
          class={cn(
            'flex flex-wrap items-center gap-1.5 text-xs transition-opacity duration-300',
            statusVisible ? 'opacity-100' : 'opacity-0',
          )}
        >
          <span class="text-foreground/65">Related terms:</span>
          {#each scene.expandedTerms ?? [] as term, tIdx (term)}
            <span
              class="demo-chip inline-flex items-center rounded-full border border-primary/25 bg-primary/8 px-2.5 py-0.5 font-medium text-primary"
              style:animation-delay={`${tIdx * 90}ms`}
            >
              + {term}
            </span>
          {/each}
        </div>
      {:else}
        <!-- Chat user bubble (zero-CLS relative overlay) -->
        <div
          class="self-end rounded-2xl rounded-br-md bg-primary px-4 py-2.5 text-[15px] leading-snug text-primary-foreground shadow-xs sm:text-base"
        >
          <div class="relative">
            <span class="invisible select-none" aria-hidden="true">{scene.question}</span>
            <span class="absolute inset-0">
              {typedQuestion}{#if isTyping}<span
                  class="demo-caret demo-caret-light"
                  aria-hidden="true"
                ></span>{/if}
            </span>
          </div>
        </div>
      {/if}

      <!-- Status / tool pill -->
      <div
        class={cn(
          'inline-flex w-fit items-center gap-2 rounded-full border bg-muted/60 px-3 py-1 text-xs text-foreground/75 transition-opacity duration-300',
          statusVisible ? 'opacity-100' : 'opacity-0',
        )}
      >
        {#if scene.id === 'python'}
          <TerminalIcon class="size-3.5 text-primary" aria-hidden="true" />
        {:else if scene.id === 'ocr'}
          <ScanTextIcon class="size-3.5 text-primary" aria-hidden="true" />
        {:else}
          <CheckIcon class="size-3.5 text-primary" aria-hidden="true" />
        {/if}
        <span>{scene.status}</span>
      </div>

      <!-- Python compact code card when on Python scene -->
      {#if scene.codeSnippet}
        <div
          class={cn(
            'overflow-x-auto rounded-lg border bg-muted/60 px-3.5 py-2.5 font-mono text-xs leading-relaxed text-foreground/85 transition-opacity duration-300',
            statusVisible ? 'opacity-100' : 'opacity-0',
          )}
        >
          {#each scene.codeSnippet as line (line)}
            <div class="whitespace-pre">{line}</div>
          {/each}
        </div>
      {/if}

      <!-- Assistant reply (zero-CLS sizer + live streamed layer) -->
      <div class="relative text-[16px] leading-relaxed text-foreground sm:text-[17px]">
        <p class="invisible select-none" aria-hidden="true">
          {#each scene.answer as seg (seg.text)}
            {seg.text}{#if seg.cite}<span
                class="mr-1.5 ml-0.5 inline-grid h-5 min-w-5 place-items-center px-1 align-[1px] text-xs font-semibold"
                >{seg.cite}</span
              >{/if}
          {/each}
        </p>
        <p class="absolute inset-0">
          {#each visibleSegments as seg, sIdx (sIdx)}
            {seg.text}{#if seg.showCite && seg.cite}
              <button
                type="button"
                onclick={() => pulseCitation(seg.cite!)}
                class={cn(
                  'mr-1.5 ml-0.5 inline-grid h-5 min-w-5 cursor-pointer place-items-center rounded px-1 align-[1px] text-xs font-semibold transition-all focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none',
                  activeCitation === seg.cite
                    ? 'bg-primary text-primary-foreground shadow-2xs'
                    : 'bg-primary/14 text-primary hover:bg-primary/25',
                )}
                aria-label={`Highlight source passage ${seg.cite}`}
              >
                {seg.cite}
              </button>
            {/if}
          {/each}{#if isStreaming}<span class="demo-caret" aria-hidden="true"></span>{/if}
        </p>
      </div>

      <!-- Source footer bar -->
      <div
        class="mt-auto flex flex-wrap items-center justify-between gap-2 border-t border-border/60 pt-3 text-xs text-foreground/70 sm:text-sm"
      >
        <div class="flex items-center gap-2">
          <span
            class="grid h-5 min-w-5 place-items-center rounded bg-primary/14 px-1 text-xs font-semibold text-primary"
            aria-hidden="true"
          >
            {scene.id === 'search' ? '3' : '1'}
          </span>
          <span>
            <span class="font-medium text-foreground">{scene.sourceFile}</span>, {scene.sourcePage}
          </span>
        </div>
        {#if scene.id === 'citations' || scene.id === 'ocr'}
          <span class="text-xs text-foreground/60">Click [1] or [2] to jump</span>
        {/if}
      </div>
    </div>

    <!-- Right pane: document page / OCR photo / Python chart / Search results -->
    <div
      class="flex flex-col justify-center border-t bg-muted/55 p-5 sm:p-7 md:border-t-0 md:border-l"
    >
      {#if scene.docLines}
        <!-- Typed PDF page or photographed warranty card -->
        <div
          class={cn(
            'relative mx-auto w-full max-w-md overflow-hidden rounded-sm px-6 py-6 text-[#2b2833] shadow-md transition-transform duration-500 sm:px-7 sm:py-7',
            scene.docKind === 'scan'
              ? '-rotate-[1.1deg] border border-[#dfd2b5] bg-[#f6eedb] font-mono text-[13px]'
              : 'border border-black/8 bg-white font-serif text-[15px]',
          )}
        >
          {#if scene.docKind === 'scan'}
            <div
              class="mb-3 flex items-center justify-between text-[11px] tracking-wide text-[#6b5d44] uppercase"
            >
              <span>Photo · OCR indexed</span>
              <span
                class="rounded bg-[#5a3a9e]/12 px-1.5 py-0.5 font-sans font-semibold text-[#5a3a9e]"
              >
                {scanningOcr ? 'Scanning...' : 'Searchable'}
              </span>
            </div>
            {#if scanningOcr && !reducedMotion}
              <div
                class="ocr-beam pointer-events-none absolute inset-x-0 top-0 h-14"
                aria-hidden="true"
              ></div>
            {/if}
          {/if}

          <p class="mb-3 font-semibold text-[#1d1a24]">{scene.docHeading}</p>

          {#each scene.docLines as line (line.text)}
            {@const isHit = Boolean(line.citation)}
            {@const isFocused = activeCitation === line.citation}
            {@const isPulsing = pulsingCitation === line.citation}
            <p class="mb-2.5 leading-relaxed last:mb-0">
              {#if isHit && stageReady}
                <mark
                  class={cn(
                    'demo-mark rounded-sm box-decoration-clone px-1 py-0.5 text-inherit transition-shadow duration-300',
                    isFocused ? 'bg-[#ffcf40]' : 'bg-[#ffe07d]/90',
                    isPulsing && 'demo-mark-pulse',
                  )}
                >
                  {line.text}
                </mark>
              {:else}
                {line.text}
              {/if}
            </p>
          {/each}
        </div>
      {:else if scene.chartBars}
        <!-- Pyodide browser chart output -->
        <div class="mx-auto w-full max-w-md rounded-xl border bg-background p-5 shadow-sm">
          <div class="flex items-baseline justify-between gap-3">
            <div>
              <p class="text-sm font-semibold text-foreground">{scene.chartTitle}</p>
              <p class="text-xs text-foreground/65">Plotted with matplotlib in your browser</p>
            </div>
            <p
              class={cn(
                'rounded-md px-2 py-0.5 text-lg font-semibold text-primary tabular-nums transition-shadow',
                pulsingCitation === 1 && 'demo-mark-pulse bg-primary/10',
              )}
            >
              {scene.chartTotal}
            </p>
          </div>

          <div
            class="mt-5 grid grid-cols-3 items-end gap-5 border-b border-border/80 px-3 pt-4 pb-0"
          >
            {#each scene.chartBars as bar, bIdx (bar.label)}
              <div class="flex flex-col items-center gap-2">
                <span
                  class={cn(
                    'text-xs font-semibold text-foreground/85 tabular-nums transition-opacity duration-300',
                    stageReady ? 'opacity-100' : 'opacity-0',
                  )}
                >
                  {bar.formatted}
                </span>
                <div class="flex h-36 w-full items-end justify-center">
                  <div
                    class="w-full max-w-16 origin-bottom rounded-t-md bg-primary transition-transform duration-700 ease-out"
                    style:height={`${bar.pct}%`}
                    style:transform={stageReady ? 'scaleY(1)' : 'scaleY(0.06)'}
                    style:transition-delay={`${bIdx * 110}ms`}
                    role="img"
                    aria-label={`${bar.label}: ${bar.formatted}`}
                  ></div>
                </div>
              </div>
            {/each}
          </div>

          <div
            class="mt-2 grid grid-cols-3 gap-5 px-3 text-center text-xs font-medium text-foreground/70"
          >
            {#each scene.chartBars as bar (bar.label)}
              <span>{bar.label}</span>
            {/each}
          </div>

          <div
            class="mt-4 flex items-center justify-between border-t border-border/60 pt-3 text-[11px] text-foreground/65"
          >
            <span>Sandboxed Pyodide iframe</span>
            <span>No server code execution</span>
          </div>
        </div>
      {:else if scene.searchHits}
        <!-- Hybrid search ranked hits -->
        <div class="mx-auto flex w-full max-w-md flex-col gap-2.5">
          {#each scene.searchHits as hit, hIdx (hit.file)}
            <div
              class={cn(
                'rounded-xl border bg-background p-3.5 shadow-2xs transition-all duration-300',
                stageReady ? 'translate-y-0 opacity-100' : 'translate-y-2 opacity-0',
              )}
              style:transition-delay={`${hIdx * 95}ms`}
            >
              <div class="flex items-center justify-between gap-2 text-xs">
                <span class="truncate font-semibold text-foreground">
                  {hit.file} <span class="font-normal text-foreground/60">· {hit.meta}</span>
                </span>
                <span
                  class="shrink-0 rounded-full bg-primary/12 px-2 py-0.5 text-[11px] font-medium text-primary"
                >
                  {hit.matchType}
                </span>
              </div>
              <p class="mt-1.5 text-sm leading-snug text-foreground/80">
                {hit.before}<mark class="rounded-xs bg-[#ffe07d]/90 px-0.5 text-[#2b2833]"
                  >{hit.matched}</mark
                >{hit.after}
              </p>
            </div>
          {/each}
        </div>
      {/if}
    </div>
  </div>
</div>

<style>
  .demo-caret {
    display: inline-block;
    width: 2px;
    height: 1.05em;
    margin-left: 2px;
    vertical-align: -0.15em;
    background: var(--primary);
    animation: demo-blink 0.8s steps(2, start) infinite;
  }

  .demo-caret-light {
    background: currentColor;
  }

  @keyframes demo-blink {
    0%,
    49% {
      opacity: 1;
    }
    50%,
    100% {
      opacity: 0;
    }
  }

  .demo-mark-pulse {
    animation: demo-highlight-pulse 0.75s ease-out 2;
  }

  @keyframes demo-highlight-pulse {
    0% {
      box-shadow: 0 0 0 0 rgb(245 158 11 / 0.75);
    }
    100% {
      box-shadow: 0 0 0 9px rgb(245 158 11 / 0);
    }
  }

  .ocr-beam {
    background: linear-gradient(
      to bottom,
      rgb(90 58 158 / 0) 0%,
      rgb(90 58 158 / 0.24) 78%,
      rgb(90 58 158 / 0.85) 100%
    );
    animation: ocr-sweep 1.15s ease-in-out infinite;
  }

  @keyframes ocr-sweep {
    0% {
      transform: translateY(-20%);
    }
    100% {
      transform: translateY(340%);
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .demo-caret,
    .demo-mark-pulse,
    .ocr-beam {
      animation: none;
    }
  }
</style>
