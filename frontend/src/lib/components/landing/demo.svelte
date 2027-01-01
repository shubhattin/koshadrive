<script lang="ts">
  /**
   * The product in one picture: a question, its answer, and the page the
   * answer came from with the passage marked. Sample content, no requests.
   */
  import { cn } from '$lib/utils';

  type Line = { text: string; hit?: boolean };
  type Example = {
    question: string;
    answer: string;
    file: string;
    page: string;
    /** How the page looks: typed, or a scan read with OCR. */
    kind: 'typed' | 'scan';
    heading: string;
    lines: Line[];
  };

  const EXAMPLES: Example[] = [
    {
      question: 'Can I leave the flat before the lease ends?',
      answer:
        'Yes. You can end it after the first six months by giving two months’ written notice. The deposit is refunded within 30 days of moving out.',
      file: 'Flat 4B lease.pdf',
      page: 'page 7',
      kind: 'typed',
      heading: '9. Ending the tenancy',
      lines: [
        {
          text: '9.1 The tenancy runs for the term stated in clause 2 unless ended earlier under this clause.',
        },
        {
          text: '9.2 After the first six months, the Tenant may end the tenancy by giving the Landlord two months’ notice in writing.',
          hit: true,
        },
        {
          text: '9.3 The Landlord shall refund the deposit within 30 days of the Tenant vacating the property, less any deductions under clause 6.',
          hit: true,
        },
        { text: '9.4 Keys must be returned on or before the final day.' },
      ],
    },
    {
      question: 'Is the fridge compressor still under warranty?',
      answer:
        'Yes, until 14 March 2034. The compressor is covered for 10 years from purchase, and the card is stamped 14 March 2024.',
      file: 'IMG_2291.jpg',
      page: 'read from a photo',
      kind: 'scan',
      heading: 'WARRANTY CARD',
      lines: [
        { text: 'Model RF-310 · Serial 88-20417' },
        { text: 'Date of purchase: 14 MAR 2024', hit: true },
        { text: 'Complete unit: 1 year' },
        { text: 'Compressor: 10 years from date of purchase', hit: true },
        { text: 'Keep this card with the original bill.' },
      ],
    },
    {
      question: 'What did we agree about the launch date?',
      answer:
        'It moved to 22 May. The team wanted two more weeks for payment testing, and Meera is telling the partners.',
      file: 'Weekly notes.docx',
      page: 'page 3',
      kind: 'typed',
      heading: 'Tuesday call',
      lines: [
        { text: 'Design review is done; only the empty states are left.' },
        {
          text: 'Launch moves from 8 May to 22 May so payments get two more weeks of testing.',
          hit: true,
        },
        { text: 'Meera to let the partners know by Friday.', hit: true },
        { text: 'Next call: same time, without the vendor.' },
      ],
    },
  ];

  let active = $state(0);
  const example = $derived(EXAMPLES[active]);
</script>

<div class="overflow-hidden rounded-2xl border bg-popover shadow-xl">
  <div
    class="flex flex-col gap-1 border-b bg-muted/50 p-2 sm:flex-row"
    role="group"
    aria-label="Sample questions"
  >
    {#each EXAMPLES as item, i (item.question)}
      <button
        type="button"
        aria-pressed={i === active}
        onclick={() => (active = i)}
        class={cn(
          'flex-1 cursor-pointer rounded-lg px-3 py-2 text-left text-sm transition-colors outline-none focus-visible:ring-2 focus-visible:ring-ring',
          i === active
            ? 'bg-popover font-medium shadow-sm'
            : 'text-foreground/70 hover:bg-popover/60 hover:text-foreground',
        )}
      >
        {item.question}
      </button>
    {/each}
  </div>

  <div class="grid md:grid-cols-[5fr_6fr]" aria-live="polite">
    <div class="flex flex-col gap-4 p-5 sm:p-7">
      <p class="self-end rounded-2xl rounded-br-md bg-primary px-4 py-2.5 text-primary-foreground">
        {example.question}
      </p>
      <p class="text-[17px] leading-relaxed">
        {example.answer}
        <span
          class="ml-0.5 inline-grid h-5 min-w-5 place-items-center rounded bg-primary/12 px-1 align-[1px] text-xs font-semibold text-primary"
          aria-hidden="true">1</span
        >
      </p>
      <p class="mt-auto flex items-center gap-2 pt-2 text-sm text-foreground/70">
        <span
          class="grid h-5 min-w-5 place-items-center rounded bg-primary/12 px-1 text-xs font-semibold text-primary"
          aria-hidden="true">1</span
        >
        <span><span class="font-medium text-foreground">{example.file}</span>, {example.page}</span>
      </p>
    </div>

    <div class="border-t bg-muted/60 p-5 sm:p-7 md:border-t-0 md:border-l">
      <div
        class={cn(
          'mx-auto h-full max-w-md bg-white px-6 py-7 text-[#2b2833] shadow-md sm:px-8',
          example.kind === 'scan' && '-rotate-[1.2deg] bg-[#f4ecd8] font-mono text-[13px]',
          example.kind === 'typed' && 'font-serif text-[15px]',
        )}
      >
        <p class="mb-3 font-semibold">{example.heading}</p>
        {#each example.lines as line (line.text)}
          <p class="mb-2.5 leading-relaxed">
            {#if line.hit}
              <mark class="rounded-sm bg-[#ffd75e] box-decoration-clone px-0.5 text-inherit"
                >{line.text}</mark
              >
            {:else}
              {line.text}
            {/if}
          </p>
        {/each}
      </div>
    </div>
  </div>
</div>
