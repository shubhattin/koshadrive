<script lang="ts">
  /** Storage and AI usage against the account's limits. */
  import { formatBytes } from '$lib/components/drive/file-helpers';
  import { Button } from '$lib/components/ui/button';
  import {
    Dialog,
    DialogContent,
    DialogDescription,
    DialogHeader,
    DialogTitle,
  } from '$lib/components/ui/dialog';
  import { Progress } from '$lib/components/ui/progress';
  import { Skeleton } from '$lib/components/ui/skeleton';
  import { queryClient } from '$lib/query-client';
  import {
    formatCount,
    meterLabel,
    metersByWindow,
    percentUsed,
    usageQueryOptions,
  } from '$lib/usage';
  import { createQuery } from '@tanstack/svelte-query';

  let { open = $bindable(false) }: { open?: boolean } = $props();

  const usageQuery = createQuery(
    () => ({ ...usageQueryOptions, enabled: open }),
    () => queryClient,
  );
  const usage = $derived(usageQuery.data);
  const daily = $derived(metersByWindow(usage?.meters ?? [], 'day'));
  const monthly = $derived(metersByWindow(usage?.meters ?? [], 'month'));

  const time = new Intl.DateTimeFormat(undefined, { hour: 'numeric', minute: '2-digit' });
  const date = new Intl.DateTimeFormat(undefined, { day: 'numeric', month: 'long' });
</script>

{#snippet meter(label: string, value: string, percent: number, unlimited: boolean)}
  <div class="flex flex-col gap-1.5">
    <div class="flex items-baseline justify-between gap-3 text-sm">
      <span>{label}</span>
      <span class="shrink-0 text-muted-foreground tabular-nums">{value}</span>
    </div>
    {#if !unlimited}
      <Progress value={percent} class="h-1.5" aria-label={label} />
    {/if}
  </div>
{/snippet}

<Dialog bind:open>
  <DialogContent class="max-h-[85dvh] max-w-md overflow-y-auto">
    <DialogHeader>
      <DialogTitle class="text-left">Usage and limits</DialogTitle>
      <DialogDescription class="text-left">What this account has used so far.</DialogDescription>
    </DialogHeader>

    {#if usageQuery.isError}
      <div class="flex flex-col items-start gap-2 text-sm">
        <p>Usage could not be loaded.</p>
        <Button size="sm" variant="outline" onclick={() => void usageQuery.refetch()}>
          Try again
        </Button>
      </div>
    {:else if !usage}
      <div class="flex flex-col gap-4" aria-busy="true">
        {#each { length: 6 }, i (i)}
          <Skeleton class="h-8 w-full" />
        {/each}
      </div>
    {:else}
      <div class="flex flex-col gap-6">
        {#if usage.ai_paused}
          <p class="rounded-lg bg-muted px-3 py-2 text-sm">
            AI features are paused for everyone until {daily.resetsAt
              ? time.format(daily.resetsAt)
              : 'midnight UTC'}. Your files and keyword search still work.
          </p>
        {/if}
        {@render meter(
          'Storage',
          usage.storage_limit == null
            ? formatBytes(usage.storage_used)
            : `${formatBytes(usage.storage_used)} of ${formatBytes(usage.storage_limit)}`,
          percentUsed(usage.storage_used, usage.storage_limit),
          usage.storage_limit == null,
        )}
        {#each [{ title: 'Today', group: daily, format: time, prefix: 'resets at' }, { title: 'This month', group: monthly, format: date, prefix: 'resets on' }] as section (section.title)}
          {#if section.group.meters.length}
            <section class="flex flex-col gap-3">
              <h3 class="flex items-baseline justify-between gap-3 text-sm font-semibold">
                {section.title}
                {#if section.group.resetsAt}
                  <span class="text-xs font-normal text-muted-foreground">
                    {section.prefix}
                    {section.format.format(section.group.resetsAt)}
                  </span>
                {/if}
              </h3>
              {#each section.group.meters as m (m.metric)}
                {@render meter(
                  meterLabel(m.metric),
                  m.limit == null
                    ? formatCount(m.used)
                    : `${formatCount(m.used)} of ${formatCount(m.limit)}`,
                  percentUsed(m.used, m.limit),
                  m.limit == null,
                )}
              {/each}
            </section>
          {/if}
        {/each}
      </div>
    {/if}
  </DialogContent>
</Dialog>
