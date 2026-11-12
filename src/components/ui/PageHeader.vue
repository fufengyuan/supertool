<template>
  <header class="flex flex-wrap items-start justify-between gap-3 mb-4">
    <div class="flex items-start gap-3 min-w-0">
      <span
        v-if="icon"
        class="flex h-9 w-9 shrink-0 items-center justify-center rounded-[10px] bg-primary/12 text-primary"
      >
        <SvgIcon :name="icon" :size="18" />
      </span>
      <div class="min-w-0">
        <div
          v-if="eyebrow"
          class="text-[10px] font-semibold uppercase tracking-[0.16em] text-base-content/35 mb-0.5"
        >{{ eyebrow }}</div>
        <h1 class="m-0 text-[22px] leading-7 font-bold tracking-[-0.02em] text-base-content truncate">{{ title }}</h1>
        <p v-if="subtitle" class="m-0 mt-0.5 text-[13px] leading-5 text-base-content/50">{{ subtitle }}</p>
      </div>
    </div>
    <div v-if="$slots.actions" class="flex flex-wrap items-center gap-2 shrink-0">
      <slot name="actions" />
    </div>
  </header>
</template>

<script setup lang="ts">
import SvgIcon from './SvgIcon.vue'

defineProps<{
  title: string
  subtitle?: string
  eyebrow?: string
  icon?: string
}>()
</script>
