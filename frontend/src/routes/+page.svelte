<script lang="ts">
  import '@fontsource-variable/bricolage-grotesque';
  import BrandMark from '$lib/components/brand-mark.svelte';
  import Demo from '$lib/components/landing/demo.svelte';
  import { Button } from '$lib/components/ui/button';
  import { ADVERTISED_LIMITS, SOURCE_URL } from '$lib/site';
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

  const FEATURES = [
    {
      title: 'Search by meaning or by exact words',
      text: 'Look for “moving out early” and find the clause titled “Ending the tenancy”. Short searches also bring up related terms, so “japan” finds the page that only says Tokyo.',
    },
    {
      title: 'Scans and photos count too',
      text: 'Scanned PDFs, receipts and photographed pages are read with OCR when you upload them. After that they search like any other document.',
    },
    {
      title: 'Answers you can check',
      text: 'Every claim from your files carries a numbered source. Click it and the document opens on that page, with the passage marked.',
    },
    {
      title: 'Exact sums, charts and diagrams',
      text: 'When an answer needs arithmetic, the assistant runs Python, right in your browser, instead of guessing. It can plot the result or draw a flowchart in the reply.',
    },
    {
      title: 'The live web, when your files aren’t enough',
      text: 'It can look up current facts and link the pages it used, kept apart from what came from your own documents.',
    },
    {
      title: 'Keep a chat to one folder',
      text: 'Point a conversation at a folder or a few files and it reads nothing else. Handy when two projects use the same words.',
    },
    {
      title: 'Ask out loud',
      text: 'Record a question instead of typing it. English, Hindi and a mix of the two all work.',
    },
  ];

  const QUESTIONS = [
    {
      q: 'Where are my files kept?',
      a: 'In private object storage (Cloudflare R2) and a Postgres database. Other users can’t list, open or search them. Files are not end-to-end encrypted, so whoever runs this server could technically read them.',
    },
    {
      q: 'Do AI companies see my documents?',
      a: 'Yes, to make them searchable. The text of your documents, and images of scanned pages, are sent through OpenRouter to AI models for indexing and for answering your questions. Voice clips go the same way. If a document must never leave your own machines, don’t upload it here.',
    },
    {
      q: 'Who handles my sign-in?',
      a: 'Our own sign-in server, which runs the open-source Better Auth. You sign in with Google or GitHub, and we receive your name, email address and profile photo. There is no password to lose.',
    },
    {
      q: 'What happens when I reach a limit?',
      a: 'That one feature waits until the limit resets: daily limits at midnight UTC, pages on the 1st of the month. Your files stay available, and keyword search keeps working.',
    },
    {
      q: 'Which files can it read?',
      a: 'PDF, Word (.docx), plain text and images. You can store any other type and download it again, but it won’t be searchable.',
    },
    {
      q: 'Can I run it myself?',
      a: 'Yes. Koshadrive is open source under the AGPL. It ships as one container and needs Postgres, an S3-compatible bucket, a Better Auth server for sign-in, and an OpenRouter key.',
    },
  ];
</script>

<svelte:head>
  <title>Koshadrive – ask your files, see the source</title>
  <meta
    name="description"
    content="Store your documents, search them by meaning, and ask questions that are answered with a link to the exact page. Works on scans and photos too. Free and open source."
  />
  <meta property="og:title" content="Koshadrive – ask your files, see the source" />
  <meta
    property="og:description"
    content="A document drive that answers questions from your files and shows you the page it used."
  />
  <meta property="og:type" content="website" />
  <meta name="twitter:card" content="summary" />
</svelte:head>

<div class="landing min-h-svh overflow-x-clip bg-background text-foreground">
  <header class="mx-auto flex h-16 max-w-6xl items-center gap-2 px-4 sm:px-6">
    <a href="/" class="mr-auto flex items-center gap-2.5 text-lg font-semibold">
      <BrandMark class="size-8" /> Koshadrive
    </a>
    <nav class="hidden items-center gap-1 sm:flex" aria-label="Page">
      <Button variant="ghost" size="sm" href="#features">Features</Button>
      <Button variant="ghost" size="sm" href="#limits">Limits</Button>
      <Button variant="ghost" size="sm" href="#questions">Questions</Button>
    </nav>
    <Button
      variant="ghost"
      size="icon"
      onclick={toggleMode}
      aria-label="Switch light or dark theme"
    >
      <SunIcon class="hidden dark:block" />
      <MoonIcon class="dark:hidden" />
    </Button>
    <Button size="sm" href={signedIn ? '/drive' : '/login'}>
      {signedIn ? 'Open my drive' : 'Sign in'}
    </Button>
  </header>

  <main>
    <section class="mx-auto max-w-6xl px-4 pt-12 pb-20 sm:px-6 sm:pt-20">
      <h1 class="display max-w-3xl text-[2.6rem] leading-[1.04] sm:text-6xl">
        Ask your files. See the page the answer came from.
      </h1>
      <p class="mt-6 max-w-xl text-lg leading-relaxed text-foreground/80">
        Koshadrive keeps your documents in one place, makes every page searchable, and answers
        questions with a link to the exact passage.
      </p>
      <div class="mt-8 flex flex-wrap items-center gap-3">
        <Button size="lg" class="h-11 px-5 text-base" href={signedIn ? '/drive' : '/login'}>
          {signedIn ? 'Open my drive' : 'Start for free'}
        </Button>
        <Button size="lg" variant="ghost" class="h-11 px-4 text-base" href={SOURCE_URL}>
          View the source
        </Button>
      </div>
      <div class="mt-14"><Demo /></div>
    </section>

    <section id="features" class="scroll-mt-6 border-t">
      <div class="mx-auto grid max-w-6xl gap-10 px-4 py-20 sm:px-6 lg:grid-cols-[1fr_2fr]">
        <h2 class="display text-3xl leading-tight sm:text-4xl lg:sticky lg:top-10 lg:self-start">
          What it does with a pile of documents
        </h2>
        <dl class="divide-y">
          {#each FEATURES as feature (feature.title)}
            <div class="grid gap-2 py-6 first:pt-0 last:pb-0 sm:grid-cols-[2fr_3fr] sm:gap-8">
              <dt class="text-lg leading-snug font-semibold">{feature.title}</dt>
              <dd class="leading-relaxed text-foreground/80">{feature.text}</dd>
            </div>
          {/each}
        </dl>
      </div>
    </section>

    <section id="limits" class="scroll-mt-6 bg-[#2f1d57] text-[#f3eefc]">
      <div class="mx-auto grid max-w-6xl gap-10 px-4 py-20 sm:px-6 lg:grid-cols-[1fr_2fr]">
        <div>
          <h2 class="display text-3xl leading-tight sm:text-4xl">Free, with fair limits</h2>
          <p class="mt-4 max-w-sm leading-relaxed text-[#d8ccf2]">
            There is no paid plan. Each account gets the same share, so the AI bill stays small
            enough to keep this open to everyone.
          </p>
        </div>
        <dl class="divide-y divide-white/15">
          {#each ADVERTISED_LIMITS as limit (limit.label)}
            <div
              class="flex flex-wrap items-baseline justify-between gap-x-6 gap-y-0.5 py-3.5 first:pt-0"
            >
              <dt>
                {limit.label}
                {#if limit.note}<span class="block text-sm text-[#c4b4e8]">{limit.note}</span>{/if}
              </dt>
              <dd class="text-lg font-semibold tabular-nums">{limit.value}</dd>
            </div>
          {/each}
        </dl>
      </div>
    </section>

    <section id="questions" class="scroll-mt-6">
      <div class="mx-auto grid max-w-6xl gap-10 px-4 py-20 sm:px-6 lg:grid-cols-[1fr_2fr]">
        <h2 class="display text-3xl leading-tight sm:text-4xl">Before you upload anything</h2>
        <div class="divide-y">
          {#each QUESTIONS as item (item.q)}
            <div class="py-6 first:pt-0 last:pb-0">
              <h3 class="text-lg font-semibold">{item.q}</h3>
              <p class="mt-2 max-w-2xl leading-relaxed text-foreground/80">{item.a}</p>
            </div>
          {/each}
        </div>
      </div>
    </section>
  </main>

  <footer class="border-t">
    <div
      class="mx-auto flex max-w-6xl flex-wrap items-center justify-between gap-x-8 gap-y-4 px-4 py-8 text-sm text-foreground/75 sm:px-6"
    >
      <p class="flex items-center gap-2.5">
        <BrandMark class="size-6" />
        <span><span lang="sa">कोश</span>, <i>kosha</i>: Sanskrit for a treasury.</span>
      </p>
      <p>
        <a class="underline underline-offset-4 hover:text-foreground" href={SOURCE_URL}
          >Source code</a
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
  :global(html) {
    scroll-behavior: smooth;
  }
  @media (prefers-reduced-motion: reduce) {
    :global(html) {
      scroll-behavior: auto;
    }
  }
</style>
