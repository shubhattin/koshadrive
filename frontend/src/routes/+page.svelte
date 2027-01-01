<script lang="ts">
  import '@fontsource-variable/bricolage-grotesque';
  import BrandMark from '$lib/components/brand-mark.svelte';
  import Demo from '$lib/components/landing/demo.svelte';
  import FeatureVignettes from '$lib/components/landing/feature-vignettes.svelte';
  import { reveal } from '$lib/components/landing/reveal';
  import { Button } from '$lib/components/ui/button';
  import { SOURCE_URL } from '$lib/site';
  import ArrowRightIcon from '@lucide/svelte/icons/arrow-right';
  import ArrowUpRightIcon from '@lucide/svelte/icons/arrow-up-right';
  import MoonIcon from '@lucide/svelte/icons/moon';
  import SunIcon from '@lucide/svelte/icons/sun';
  import { toggleMode } from 'mode-watcher';
  import { onMount } from 'svelte';

  /** The auth client isn't loaded here, to keep the page light. The app leaves this hint. */
  let signedIn = $state(false);
  onMount(() => {
    try {
      signedIn = localStorage.getItem('koshadrive:signed-in') !== null;
    } catch {
      // Storage blocked: keep "Sign in".
    }
  });

  const QUESTIONS = [
    {
      tag: 'Storage',
      q: 'Where are my files kept?',
      a: 'In private Cloudflare R2 storage and a Postgres database. Other users cannot list, open, or search them. Files are not end-to-end encrypted, so whoever runs the server could technically read them.',
    },
    {
      tag: 'AI models',
      q: 'Do AI companies see my documents?',
      a: 'Yes, to index them and answer your questions. Document text, scanned page images, and voice clips are sent through OpenRouter to AI models. If a document must never leave your own machine, do not upload it here.',
    },
    {
      tag: 'Sign-in',
      q: 'Who handles my sign-in?',
      a: 'Our own self-hosted Better Auth server. You sign in with Google or GitHub, and we receive your name, email address, and profile photo. There is no password to lose.',
    },
    {
      tag: 'File types',
      q: 'Which files can it read?',
      a: 'PDF, Word (.docx), plain text, and images, including scans and phone photos read with OCR. You can store and download any other file type too, though it will not be searchable.',
    },
    {
      tag: 'Self-hosting',
      q: 'Can I run it myself?',
      a: 'Yes. Koshadrive is free and open source under AGPL-3.0. It ships as one Docker container and needs Postgres with pgvector, an S3-compatible bucket, a Better Auth server, and an OpenRouter key.',
    },
  ];

  const STACK_ITEMS = [
    'Rust (axum)',
    'SvelteKit',
    'Postgres + pgvector',
    'Cloudflare R2',
    'Pyodide',
    'Better Auth',
    'AGPL-3.0',
  ];
</script>

<svelte:head>
  <title>Koshadrive: ask your files, see the source</title>
  <meta
    name="description"
    content="Store your documents, search them by meaning, and ask questions answered with a link to the exact page. Works on scans and photos too. Free and open source."
  />
  <meta property="og:title" content="Koshadrive: ask your files, see the source" />
  <meta
    property="og:description"
    content="A document drive that answers questions from your files and opens the exact page it used."
  />
  <meta property="og:type" content="website" />
  <meta name="twitter:card" content="summary" />
</svelte:head>

<div class="landing relative min-h-svh overflow-x-clip bg-background text-foreground">
  <!-- Subtle ambient paper glow behind hero -->
  <div
    class="hero-backdrop pointer-events-none absolute inset-x-0 top-0 h-[42rem]"
    aria-hidden="true"
  ></div>

  <header class="sticky top-0 z-30 border-b border-border/60 bg-background/85 backdrop-blur-md">
    <div class="mx-auto flex h-16 max-w-6xl items-center gap-2 px-4 sm:px-6">
      <a
        href="/"
        class="mr-auto flex items-center gap-2.5 rounded-md text-lg font-semibold tracking-tight focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none"
      >
        <BrandMark class="size-8" />
        <span class="display">Koshadrive</span>
      </a>

      <nav class="hidden items-center gap-1 sm:flex" aria-label="Page sections">
        <Button variant="ghost" size="sm" href="#demo">Demo</Button>
        <Button variant="ghost" size="sm" href="#features">Features</Button>
        <Button variant="ghost" size="sm" href="#questions">Questions</Button>
      </nav>

      <Button
        variant="ghost"
        size="icon"
        onclick={toggleMode}
        aria-label="Switch light or dark theme"
        class="cursor-pointer"
      >
        <SunIcon class="hidden dark:block" />
        <MoonIcon class="dark:hidden" />
      </Button>

      <Button size="sm" href={signedIn ? '/drive' : '/login'}>
        {signedIn ? 'Open my drive' : 'Sign in'}
      </Button>
    </div>
  </header>

  <main class="relative">
    <!-- Hero -->
    <section class="mx-auto max-w-6xl px-4 pt-9 pb-16 sm:px-6 sm:pt-12 sm:pb-22">
      <div class="max-w-4xl">
        <a
          href={SOURCE_URL}
          class="inline-flex items-center gap-2 rounded-full border border-primary/25 bg-primary/8 px-3 py-1 text-xs font-medium text-primary transition-colors hover:bg-primary/14 focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none"
        >
          <span class="size-1.5 rounded-full bg-primary" aria-hidden="true"></span>
          <span>Free &amp; open source · AGPL-3.0</span>
          <ArrowUpRightIcon class="size-3.5" aria-hidden="true" />
        </a>

        <h1 class="display mt-4 text-[2.35rem] leading-[1.05] sm:text-[3.35rem] lg:text-[3.75rem]">
          Ask your files.<br class="hidden sm:inline" />
          Jump straight to the <span class="hero-highlight">exact page</span>.
        </h1>

        <p class="mt-4 max-w-xl text-base leading-relaxed text-foreground/80 sm:text-lg">
          Koshadrive keeps your PDFs, Word docs, scans, and photos in one place, searches them by
          meaning or exact words, and cites the passage behind every answer.
        </p>

        <div class="mt-6 flex flex-wrap items-center gap-3">
          <Button size="lg" class="group h-11 px-5 text-base" href={signedIn ? '/drive' : '/login'}>
            {signedIn ? 'Open my drive' : 'Start for free'}
            <ArrowRightIcon
              class="size-4 transition-transform duration-200 group-hover:translate-x-0.5"
              aria-hidden="true"
            />
          </Button>
          <Button size="lg" variant="outline" class="h-11 px-4 text-base" href={SOURCE_URL}>
            View the source
          </Button>
        </div>

        <p class="mt-3.5 text-xs text-foreground/65 sm:text-sm">
          Sign in with Google or GitHub · Works on PDF, DOCX, plain text, scans, and photos
        </p>
      </div>

      <div id="demo" class="mt-8 scroll-mt-24 sm:mt-10">
        <Demo />
      </div>
    </section>

    <!-- Visual feature vignettes -->
    <section id="features" class="scroll-mt-20 border-t border-border/70 py-18 sm:py-24">
      <div class="mx-auto max-w-6xl px-4 sm:px-6">
        <div use:reveal class="max-w-2xl">
          <p class="text-xs font-semibold tracking-wider text-primary uppercase">
            How it works on real files
          </p>
          <h2 class="display mt-2 text-3xl leading-tight sm:text-4xl">
            Built for the messy pile of documents you already have
          </h2>
          <p class="mt-3 text-base leading-relaxed text-foreground/75 sm:text-lg">
            Contracts, scanned warranty cards, utility bills, trip notes. Search them, group them in
            folders, run calculations in your browser, or ask out loud.
          </p>
        </div>

        <div class="mt-10 sm:mt-12">
          <FeatureVignettes />
        </div>
      </div>
    </section>

    <!-- Honest FAQ -->
    <section id="questions" class="scroll-mt-20 border-t border-border/70 py-18 sm:py-24">
      <div class="mx-auto grid max-w-6xl gap-10 px-4 sm:px-6 lg:grid-cols-[1fr_2fr] lg:gap-14">
        <div use:reveal class="lg:sticky lg:top-24 lg:self-start">
          <p class="text-xs font-semibold tracking-wider text-primary uppercase">Plain answers</p>
          <h2 class="display mt-2 text-3xl leading-tight sm:text-4xl">
            Before you upload anything
          </h2>
          <p class="mt-3 max-w-sm text-sm leading-relaxed text-foreground/75 sm:text-base">
            No buried fine print. Here is where your files sit, what gets sent to AI models, and how
            sign-in works.
          </p>
        </div>

        <div class="divide-y divide-border/80">
          {#each QUESTIONS as item, i (item.q)}
            <div use:reveal={{ delay: i * 45 }} class="py-6 first:pt-0 last:pb-0">
              <div class="flex flex-wrap items-center gap-2.5">
                <span
                  class="rounded-full bg-primary/10 px-2.5 py-0.5 text-[11px] font-semibold text-primary"
                >
                  {item.tag}
                </span>
                <h3 class="text-lg font-semibold text-foreground">{item.q}</h3>
              </div>
              <p class="mt-2.5 max-w-2xl text-[15px] leading-relaxed text-foreground/80">
                {item.a}
              </p>
            </div>
          {/each}
        </div>
      </div>
    </section>

    <!-- Final CTA & low-key technical details -->
    <section class="border-t border-border/70 py-16 sm:py-20">
      <div class="mx-auto max-w-6xl px-4 sm:px-6">
        <div
          use:reveal
          class="overflow-hidden rounded-2xl border border-primary/20 bg-popover p-7 shadow-sm sm:p-10"
        >
          <div class="flex flex-col justify-between gap-6 md:flex-row md:items-center">
            <div class="max-w-xl">
              <h2 class="display text-2xl leading-tight sm:text-3xl">
                Put your documents to work for free
              </h2>
              <p class="mt-2 text-sm leading-relaxed text-foreground/75 sm:text-base">
                Sign in with Google or GitHub to start using Koshadrive, or deploy your own copy
                from the source repository.
              </p>
            </div>
            <div class="flex flex-wrap items-center gap-3">
              <Button size="lg" class="h-11 px-5 text-base" href={signedIn ? '/drive' : '/login'}>
                {signedIn ? 'Open my drive' : 'Start for free'}
                <ArrowRightIcon class="size-4" aria-hidden="true" />
              </Button>
              <Button size="lg" variant="outline" class="h-11 px-4 text-base" href={SOURCE_URL}>
                GitHub
              </Button>
            </div>
          </div>

          <div
            class="mt-7 flex flex-wrap items-center justify-between gap-x-6 gap-y-2 border-t border-border/70 pt-5 text-xs text-foreground/65"
          >
            <div class="flex flex-wrap items-center gap-x-2 gap-y-1">
              {#each STACK_ITEMS as item, idx (item)}
                {#if idx > 0}<span aria-hidden="true" class="text-foreground/30">·</span>{/if}
                <span>{item}</span>
              {/each}
            </div>
            <div class="flex items-center gap-4">
              <a
                class="underline underline-offset-4 transition-colors hover:text-foreground"
                href={`${SOURCE_URL}/blob/main/docs/self-hosting.md`}
              >
                Self-hosting guide
              </a>
              <a
                class="underline underline-offset-4 transition-colors hover:text-foreground"
                href={`${SOURCE_URL}/blob/main/LICENSE`}
              >
                AGPL-3.0 licence
              </a>
            </div>
          </div>
        </div>
      </div>
    </section>
  </main>

  <footer class="border-t border-border/70">
    <div
      class="mx-auto flex max-w-6xl flex-wrap items-center justify-between gap-x-8 gap-y-4 px-4 py-8 text-sm text-foreground/75 sm:px-6"
    >
      <p class="flex items-center gap-2.5">
        <BrandMark class="size-6" />
        <span><span lang="sa">कोश</span>, <i>kosha</i>: Sanskrit for a treasury.</span>
      </p>
      <p>
        <a
          class="underline underline-offset-4 transition-colors hover:text-foreground"
          href={SOURCE_URL}>Source code</a
        >, AGPL-3.0
      </p>
    </div>
  </footer>
</div>

<style>
  .display {
    font-family: 'Bricolage Grotesque Variable', var(--font-sans);
    font-weight: 650;
    letter-spacing: -0.025em;
    text-wrap: balance;
  }

  .hero-backdrop {
    background-image:
      radial-gradient(
        60% 55% at 22% 0%,
        color-mix(in oklch, var(--primary) 13%, transparent),
        transparent 72%
      ),
      radial-gradient(
        45% 45% at 85% 12%,
        color-mix(in oklch, var(--primary) 8%, transparent),
        transparent 70%
      ),
      radial-gradient(color-mix(in oklch, var(--foreground) 9%, transparent) 1px, transparent 1px);
    background-size:
      100% 100%,
      100% 100%,
      24px 24px;
    mask-image: linear-gradient(to bottom, black 0%, black 55%, transparent 100%);
  }

  .hero-highlight {
    position: relative;
    display: inline-block;
    padding-inline: 0.1em;
    border-radius: 0.2em;
    background: linear-gradient(
      to top,
      color-mix(in oklch, var(--primary) 20%, transparent) 0%,
      color-mix(in oklch, var(--primary) 14%, transparent) 58%,
      transparent 58%
    );
  }

  :global(html) {
    scroll-behavior: smooth;
  }

  @media (prefers-reduced-motion: reduce) {
    :global(html) {
      scroll-behavior: auto;
    }
  }
</style>
