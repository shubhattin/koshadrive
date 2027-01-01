<script lang="ts">
  /**
   * Visual feature vignettes: small, interactive-feeling UI slices that show
   * how Koshadrive actually works rather than a list of text or uniform cards.
   */
  import { reveal } from '$lib/components/landing/reveal';
  import { cn } from '$lib/utils';
  import ExternalLinkIcon from '@lucide/svelte/icons/external-link';
  import FileIcon from '@lucide/svelte/icons/file';
  import FileTextIcon from '@lucide/svelte/icons/file-text';
  import FolderIcon from '@lucide/svelte/icons/folder';
  import FolderOpenIcon from '@lucide/svelte/icons/folder-open';
  import GlobeIcon from '@lucide/svelte/icons/globe';
  import ImageIcon from '@lucide/svelte/icons/image';
  import MicIcon from '@lucide/svelte/icons/mic';
  import ScanTextIcon from '@lucide/svelte/icons/scan-text';
  import SearchIcon from '@lucide/svelte/icons/search';
  import TerminalIcon from '@lucide/svelte/icons/terminal';

  // Vignette 1: Hybrid search switcher
  const SEARCH_DEMOS = [
    {
      query: 'japan',
      badge: 'Related terms',
      expanded: ['Tokyo', 'Kyoto'],
      file: 'Trip itinerary.pdf',
      page: 'page 2',
      snippetBefore: 'Morning Shinkansen from ',
      snippetHit: 'Tokyo Station to Kyoto',
      snippetAfter: ', seat 14C.',
    },
    {
      query: 'moving out early',
      badge: 'Meaning',
      expanded: ['Ending tenancy', 'Notice'],
      file: 'Flat 4B lease.pdf',
      page: 'page 7',
      snippetBefore: '9.2 ',
      snippetHit: 'Two months’ notice in writing',
      snippetAfter: ' after the first six months.',
    },
    {
      query: '88-20417',
      badge: 'Exact word',
      expanded: [],
      file: 'IMG_2291.jpg',
      page: 'OCR photo',
      snippetBefore: 'Model RF-310 · Serial ',
      snippetHit: '88-20417',
      snippetAfter: ' · 10-year compressor cover.',
    },
  ];
  let searchIdx = $state(0);
  const currentSearch = $derived(SEARCH_DEMOS[searchIdx]);

  // Vignette 3: Folder scope switcher
  const FOLDERS = [
    {
      name: 'Apartment',
      files: [
        'Flat 4B lease.pdf',
        'Move-in checklist.docx',
        'Deposit receipt.jpg',
        'Society rules.pdf',
      ],
      samplePrompt: 'When is the security deposit due back?',
    },
    {
      name: 'Tax 2026',
      files: ['Form 16.pdf', 'Rent receipts.pdf', 'Advance tax challan.png'],
      samplePrompt: 'What total TDS was deducted this year?',
    },
    {
      name: 'Trip notes',
      files: ['Trip itinerary.pdf', 'Rail pass receipt.jpg', 'Packing checklist.txt'],
      samplePrompt: 'Which platform does the morning train leave from?',
    },
  ];
  let folderIdx = $state(0);
  const currentFolder = $derived(FOLDERS[folderIdx]);

  // Vignette 6: Voice input switcher
  const VOICE_SAMPLES = [
    {
      label: 'Mixed',
      spoken: '“March ka electricity bill kitna tha?”',
      reply: 'March electricity bill was ₹4,610 (due 12 April).',
      cite: 'March bill.pdf, p. 1',
    },
    {
      label: 'Hindi',
      spoken: '“किराए की रसीद किस फ़ोल्डर में है?”',
      reply: 'Found Rent receipts.pdf inside Tax 2026.',
      cite: 'Tax 2026',
    },
    {
      label: 'English',
      spoken: '“List every maintenance fee mentioned in the lease.”',
      reply: 'Monthly maintenance is ₹3,200, payable by the 5th.',
      cite: 'Flat 4B lease.pdf, p. 4',
    },
  ];
  let voiceIdx = $state(0);
  const currentVoice = $derived(VOICE_SAMPLES[voiceIdx]);

  const WAVE_HEIGHTS = [32, 68, 48, 92, 60, 84, 38, 96, 54, 78, 42, 64, 36];
</script>

<div class="grid gap-5 lg:grid-cols-12">
  <!-- 1. Hybrid search (wide 7-col card) -->
  <article
    use:reveal={{ delay: 0 }}
    class="group flex flex-col justify-between rounded-2xl border bg-popover p-6 shadow-xs transition-colors hover:border-primary/35 lg:col-span-7"
  >
    <div>
      <p class="text-xs font-semibold tracking-wide text-primary uppercase">Hybrid search</p>
      <h3 class="mt-1.5 text-xl font-semibold tracking-tight">
        Find by meaning, exact words, or related terms
      </h3>
      <p class="mt-2 max-w-xl text-sm leading-relaxed text-foreground/75">
        One search box blends semantic search with exact keyword lookup. Short queries also pull in
        related words, so “japan” finds a page that only says Tokyo.
      </p>
    </div>

    <div class="mt-6 rounded-xl border bg-muted/45 p-4">
      <div
        class="flex flex-wrap items-center gap-1.5"
        role="group"
        aria-label="Try a sample search"
      >
        <span class="mr-1 text-xs text-foreground/60">Try:</span>
        {#each SEARCH_DEMOS as demo, i (demo.query)}
          <button
            type="button"
            aria-pressed={i === searchIdx}
            onclick={() => (searchIdx = i)}
            class={cn(
              'cursor-pointer rounded-full px-2.5 py-1 text-xs font-medium transition-colors focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none',
              i === searchIdx
                ? 'bg-primary text-primary-foreground'
                : 'bg-background text-foreground/75 ring-1 ring-border hover:text-foreground',
            )}
          >
            {demo.query}
          </button>
        {/each}
      </div>

      <div class="mt-3 flex items-center gap-2 rounded-lg border bg-background px-3 py-2 text-sm">
        <SearchIcon class="size-4 shrink-0 text-primary" aria-hidden="true" />
        <span class="font-medium text-foreground">{currentSearch.query}</span>
        {#if currentSearch.expanded.length > 0}
          <div class="ml-auto hidden flex-wrap gap-1 sm:flex">
            {#each currentSearch.expanded as term (term)}
              <span
                class="rounded bg-primary/10 px-1.5 py-0.5 text-[11px] font-medium text-primary"
              >
                + {term}
              </span>
            {/each}
          </div>
        {/if}
      </div>

      <div class="mt-3 rounded-lg border bg-background p-3">
        <div class="flex items-center justify-between gap-2 text-xs">
          <span class="font-semibold text-foreground">
            {currentSearch.file}
            <span class="font-normal text-foreground/60">· {currentSearch.page}</span>
          </span>
          <span class="rounded-full bg-primary/12 px-2 py-0.5 text-[11px] font-medium text-primary">
            {currentSearch.badge}
          </span>
        </div>
        <p class="mt-1.5 text-sm text-foreground/80">
          {currentSearch.snippetBefore}<mark
            class="rounded-xs bg-[#ffe07d]/90 px-0.5 text-[#2b2833]"
            >{currentSearch.snippetHit}</mark
          >{currentSearch.snippetAfter}
        </p>
      </div>
    </div>
  </article>

  <!-- 2. OCR & file formats (5-col card) -->
  <article
    use:reveal={{ delay: 70 }}
    class="flex flex-col justify-between rounded-2xl border bg-popover p-6 shadow-xs transition-colors hover:border-primary/35 lg:col-span-5"
  >
    <div>
      <p class="text-xs font-semibold tracking-wide text-primary uppercase">Upload & OCR</p>
      <h3 class="mt-1.5 text-xl font-semibold tracking-tight">Scans and photos read on upload</h3>
      <p class="mt-2 text-sm leading-relaxed text-foreground/75">
        PDF, Word (.docx), plain text, and images are indexed automatically. Scanned pages and phone
        photos go through OCR. Any other file type can still be stored and downloaded.
      </p>
    </div>

    <div class="mt-6 flex flex-col gap-3 rounded-xl border bg-muted/45 p-4">
      <div
        class="relative overflow-hidden rounded-lg border border-[#dfd2b5] bg-[#f6eedb] p-3 font-mono text-xs text-[#2b2833]"
      >
        <div
          class="flex items-center justify-between text-[10px] font-semibold tracking-wide text-[#6b5d44] uppercase"
        >
          <span class="inline-flex items-center gap-1">
            <ScanTextIcon class="size-3 text-[#5a3a9e]" aria-hidden="true" />
            Receipt_Mar.jpg
          </span>
          <span class="text-[#5a3a9e]">OCR ready</span>
        </div>
        <p class="mt-1.5 leading-relaxed">
          METER #40291 · UNITS 318 kWh<br />
          AMOUNT DUE: <mark class="rounded-xs bg-[#ffe07d] px-0.5 text-inherit">₹4,610.00</mark>
        </p>
        <div
          class="vignette-scan pointer-events-none absolute inset-x-0 top-0 h-8"
          aria-hidden="true"
        ></div>
      </div>

      <div class="grid grid-cols-2 gap-1.5 text-xs">
        <div class="flex items-center gap-1.5 rounded-md border bg-background px-2.5 py-1.5">
          <FileTextIcon class="size-3.5 text-primary" aria-hidden="true" />
          <span class="font-medium">PDF & DOCX</span>
        </div>
        <div class="flex items-center gap-1.5 rounded-md border bg-background px-2.5 py-1.5">
          <ImageIcon class="size-3.5 text-primary" aria-hidden="true" />
          <span class="font-medium">Photos & scans</span>
        </div>
        <div class="flex items-center gap-1.5 rounded-md border bg-background px-2.5 py-1.5">
          <FileTextIcon class="size-3.5 text-primary" aria-hidden="true" />
          <span class="font-medium">Plain text</span>
        </div>
        <div
          class="flex items-center gap-1.5 rounded-md border bg-background px-2.5 py-1.5 text-foreground/70"
        >
          <FileIcon class="size-3.5" aria-hidden="true" />
          <span>Any file stored</span>
        </div>
      </div>
    </div>
  </article>

  <!-- 3. Scoped chats & folders (5-col card) -->
  <article
    use:reveal={{ delay: 0 }}
    class="flex flex-col justify-between rounded-2xl border bg-popover p-6 shadow-xs transition-colors hover:border-primary/35 lg:col-span-5"
  >
    <div>
      <p class="text-xs font-semibold tracking-wide text-primary uppercase">Folders & scope</p>
      <h3 class="mt-1.5 text-xl font-semibold tracking-tight">Keep a chat to one folder</h3>
      <p class="mt-2 text-sm leading-relaxed text-foreground/75">
        Organize files into folders, rename, move, and preview them. Point a chat at one folder or
        chosen files so unrelated projects never mix.
      </p>
    </div>

    <div class="mt-6 rounded-xl border bg-muted/45 p-4">
      <div class="flex flex-wrap gap-1.5" role="group" aria-label="Choose active folder scope">
        {#each FOLDERS as folder, i (folder.name)}
          {@const selected = i === folderIdx}
          <button
            type="button"
            aria-pressed={selected}
            onclick={() => (folderIdx = i)}
            class={cn(
              'inline-flex cursor-pointer items-center gap-1.5 rounded-lg px-2.5 py-1.5 text-xs font-medium transition-colors focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none',
              selected
                ? 'bg-primary text-primary-foreground shadow-2xs'
                : 'bg-background text-foreground/75 ring-1 ring-border hover:text-foreground',
            )}
          >
            {#if selected}
              <FolderOpenIcon class="size-3.5" aria-hidden="true" />
            {:else}
              <FolderIcon class="size-3.5" aria-hidden="true" />
            {/if}
            {folder.name}
          </button>
        {/each}
      </div>

      <div class="mt-3 rounded-lg border bg-background p-3">
        <div class="flex items-center justify-between text-xs">
          <span class="font-medium text-primary">
            Scope: {currentFolder.name} ({currentFolder.files.length} files)
          </span>
          <span class="text-foreground/55">Others ignored</span>
        </div>
        <ul class="mt-2 flex flex-wrap gap-1.5 text-xs text-foreground/80">
          {#each currentFolder.files as file (file)}
            <li class="rounded bg-muted px-2 py-0.5">{file}</li>
          {/each}
        </ul>
        <p class="mt-2.5 border-t pt-2 text-xs text-foreground/70">
          Ask: <span class="font-medium text-foreground">“{currentFolder.samplePrompt}”</span>
        </p>
      </div>
    </div>
  </article>

  <!-- 4. Python in browser, Mermaid diagrams & math (wide 7-col card) -->
  <article
    use:reveal={{ delay: 70 }}
    class="flex flex-col justify-between rounded-2xl border bg-popover p-6 shadow-xs transition-colors hover:border-primary/35 lg:col-span-7"
  >
    <div>
      <p class="text-xs font-semibold tracking-wide text-primary uppercase">
        In-browser Python, diagrams & math
      </p>
      <h3 class="mt-1.5 text-xl font-semibold tracking-tight">
        Exact sums, charts, flowcharts, and equations
      </h3>
      <p class="mt-2 max-w-xl text-sm leading-relaxed text-foreground/75">
        For numbers, the assistant runs Python privately inside your own browser using Pyodide
        instead of guessing. Replies also render Mermaid diagrams and formatted math.
      </p>
    </div>

    <div class="mt-6 grid gap-3 rounded-xl border bg-muted/45 p-4 sm:grid-cols-2">
      <!-- Mini Pyodide + math tile -->
      <div class="flex flex-col justify-between rounded-lg border bg-background p-3.5">
        <div class="flex items-center justify-between gap-2 text-xs">
          <span class="inline-flex items-center gap-1.5 font-semibold text-foreground">
            <TerminalIcon class="size-3.5 text-primary" aria-hidden="true" />
            Pyodide sandbox
          </span>
          <span class="rounded bg-primary/10 px-1.5 py-0.5 text-[10px] font-semibold text-primary">
            Local
          </span>
        </div>

        <div
          class="mt-3 rounded-md bg-muted/65 px-2.5 py-2 font-mono text-[11px] text-foreground/85"
        >
          avg = sum([5190, 5020, 4610]) / 3
        </div>

        <div class="mt-3 flex items-baseline justify-between border-t pt-2.5">
          <span class="font-serif text-sm text-foreground/80 italic">
            x̄ = (1/3) Σ c<sub>i</sub>
          </span>
          <span class="text-sm font-semibold text-primary tabular-nums">₹4,940</span>
        </div>
      </div>

      <!-- Mini Mermaid flowchart preview -->
      <div class="flex flex-col justify-between rounded-lg border bg-background p-3.5">
        <div class="flex items-center justify-between text-xs">
          <span class="font-semibold text-foreground">Mermaid diagram in reply</span>
          <span class="text-[11px] text-foreground/55">SVG</span>
        </div>

        <svg
          viewBox="0 0 276 92"
          class="mt-2.5 h-24 w-full text-foreground"
          role="img"
          aria-label="Flowchart: Upload leads to OCR and index, then Cited answer"
        >
          <defs>
            <marker
              id="kd-arrow"
              viewBox="0 0 10 10"
              refX="8"
              refY="5"
              markerWidth="5"
              markerHeight="5"
              orient="auto-start-reverse"
            >
              <path d="M 0 1 L 10 5 L 0 9 z" fill="currentColor" opacity="0.55" />
            </marker>
          </defs>
          <rect
            x="4"
            y="26"
            width="64"
            height="34"
            rx="7"
            fill="color-mix(in oklch, var(--primary) 13%, transparent)"
            stroke="var(--primary)"
            stroke-width="1.2"
          />
          <text
            x="36"
            y="47"
            text-anchor="middle"
            font-size="11"
            font-weight="600"
            fill="currentColor"
          >
            Upload
          </text>

          <line
            x1="68"
            y1="43"
            x2="92"
            y2="43"
            stroke="currentColor"
            stroke-opacity="0.45"
            stroke-width="1.5"
            marker-end="url(#kd-arrow)"
          />

          <rect
            x="96"
            y="26"
            width="80"
            height="34"
            rx="7"
            fill="var(--muted)"
            stroke="var(--border)"
            stroke-width="1.2"
          />
          <text
            x="136"
            y="47"
            text-anchor="middle"
            font-size="11"
            font-weight="500"
            fill="currentColor"
          >
            OCR + index
          </text>

          <line
            x1="176"
            y1="43"
            x2="200"
            y2="43"
            stroke="currentColor"
            stroke-opacity="0.45"
            stroke-width="1.5"
            marker-end="url(#kd-arrow)"
          />

          <rect x="204" y="26" width="68" height="34" rx="7" fill="var(--primary)" />
          <text
            x="238"
            y="47"
            text-anchor="middle"
            font-size="11"
            font-weight="600"
            fill="var(--primary-foreground)"
          >
            Cited [1]
          </text>
        </svg>

        <p class="text-[11px] text-foreground/60">Rendered inline with download support</p>
      </div>
    </div>
  </article>

  <!-- 5. Live web search kept separate (6-col card) -->
  <article
    use:reveal={{ delay: 0 }}
    class="flex flex-col justify-between rounded-2xl border bg-popover p-6 shadow-xs transition-colors hover:border-primary/35 lg:col-span-6"
  >
    <div>
      <p class="text-xs font-semibold tracking-wide text-primary uppercase">Live web search</p>
      <h3 class="mt-1.5 text-xl font-semibold tracking-tight">
        Check current facts without blurring your files
      </h3>
      <p class="mt-2 text-sm leading-relaxed text-foreground/75">
        When your documents do not have today’s answer, chat can search the live web and link the
        pages it read, clearly separated from your own files.
      </p>
    </div>

    <div class="mt-6 rounded-xl border bg-muted/45 p-4">
      <p class="text-sm leading-relaxed text-foreground">
        Your loan agreement lists a floating spread of 2.15% over the repo rate
        <span
          class="ml-0.5 inline-grid h-5 min-w-5 place-items-center rounded bg-primary/14 px-1 align-[1px] text-xs font-semibold text-primary"
          aria-hidden="true">1</span
        >. The current published benchmark is listed in the latest central bank release
        <span
          class="ml-0.5 inline-flex items-center gap-0.5 rounded bg-background px-1.5 py-0.5 align-[1px] text-[11px] font-medium text-foreground/80 ring-1 ring-border"
        >
          <GlobeIcon class="size-3" aria-hidden="true" />
          web
        </span>.
      </p>

      <div class="mt-3.5 grid gap-2 sm:grid-cols-2">
        <div class="flex items-center gap-2 rounded-lg border bg-background px-3 py-2 text-xs">
          <span
            class="grid size-5 shrink-0 place-items-center rounded bg-primary/14 font-semibold text-primary"
          >
            1
          </span>
          <div class="min-w-0">
            <p class="truncate font-medium text-foreground">Home loan terms.pdf</p>
            <p class="text-[11px] text-foreground/60">From your drive · page 4</p>
          </div>
        </div>
        <div class="flex items-center gap-2 rounded-lg border bg-background px-3 py-2 text-xs">
          <GlobeIcon class="size-4 shrink-0 text-foreground/65" aria-hidden="true" />
          <div class="min-w-0 flex-1">
            <p class="truncate font-medium text-foreground">Policy rate bulletin</p>
            <p class="text-[11px] text-foreground/60">Live web source</p>
          </div>
          <ExternalLinkIcon class="size-3.5 shrink-0 text-foreground/45" aria-hidden="true" />
        </div>
      </div>
    </div>
  </article>

  <!-- 6. Voice input (6-col card) -->
  <article
    use:reveal={{ delay: 70 }}
    class="flex flex-col justify-between rounded-2xl border bg-popover p-6 shadow-xs transition-colors hover:border-primary/35 lg:col-span-6"
  >
    <div>
      <p class="text-xs font-semibold tracking-wide text-primary uppercase">Voice input</p>
      <h3 class="mt-1.5 text-xl font-semibold tracking-tight">
        Ask out loud in English, Hindi, or a mix
      </h3>
      <p class="mt-2 text-sm leading-relaxed text-foreground/75">
        Record a question instead of typing it. Switch freely between English and Hindi in the same
        sentence.
      </p>
    </div>

    <div class="mt-6 rounded-xl border bg-muted/45 p-4">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div
          class="flex items-center gap-1.5"
          role="group"
          aria-label="Choose voice language sample"
        >
          {#each VOICE_SAMPLES as sample, i (sample.label)}
            <button
              type="button"
              aria-pressed={i === voiceIdx}
              onclick={() => (voiceIdx = i)}
              class={cn(
                'cursor-pointer rounded-full px-2.5 py-1 text-xs font-medium transition-colors focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none',
                i === voiceIdx
                  ? 'bg-primary text-primary-foreground'
                  : 'bg-background text-foreground/75 ring-1 ring-border hover:text-foreground',
              )}
            >
              {sample.label}
            </button>
          {/each}
        </div>

        <div
          class="flex items-center gap-2 rounded-full bg-background px-2.5 py-1 ring-1 ring-border"
        >
          <MicIcon class="size-3.5 text-primary" aria-hidden="true" />
          <div class="flex h-4 items-center gap-0.5" aria-hidden="true">
            {#each WAVE_HEIGHTS as height, wIdx (wIdx)}
              <span
                class="voice-bar w-0.5 rounded-full bg-primary/75"
                style:height={`${Math.max(4, Math.round(height * 0.15))}px`}
                style:animation-delay={`${wIdx * 90}ms`}
              ></span>
            {/each}
          </div>
        </div>
      </div>

      <div class="mt-3 rounded-lg border bg-background p-3">
        <p class="text-sm font-medium text-foreground">{currentVoice.spoken}</p>
        <p class="mt-1.5 text-xs leading-relaxed text-foreground/75">
          {currentVoice.reply}
          <span
            class="ml-1 inline-block rounded bg-primary/12 px-1.5 py-0.5 font-medium text-primary"
          >
            {currentVoice.cite}
          </span>
        </p>
      </div>
    </div>
  </article>
</div>

<style>
  .vignette-scan {
    background: linear-gradient(
      to bottom,
      rgb(90 58 158 / 0) 0%,
      rgb(90 58 158 / 0.18) 80%,
      rgb(90 58 158 / 0.65) 100%
    );
    animation: vignette-sweep 3.2s ease-in-out infinite;
  }

  @keyframes vignette-sweep {
    0% {
      transform: translateY(-40%);
    }
    50% {
      transform: translateY(310%);
    }
    100% {
      transform: translateY(-40%);
    }
  }

  .voice-bar {
    transform-origin: center;
    animation: voice-pulse 1.3s ease-in-out infinite;
  }

  @keyframes voice-pulse {
    0%,
    100% {
      transform: scaleY(0.55);
      opacity: 0.55;
    }
    50% {
      transform: scaleY(1.15);
      opacity: 1;
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .vignette-scan,
    .voice-bar {
      animation: none;
    }
  }
</style>
