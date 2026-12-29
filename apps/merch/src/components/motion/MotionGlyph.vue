<script setup lang="ts">
import type { Action } from '../../motion/model'

defineProps<{ name: Action }>()
</script>

<template>
  <svg viewBox="0 0 44 44" stroke="currentColor" stroke-width="2.4" stroke-linejoin="round" stroke-linecap="round" aria-hidden="true">
    <g v-if="name === 'peel'">
      <path fill="var(--paper)" d="M37 22c0-10-7-17-16-17S4 13 4 22a17 17 0 0018 17c7-1 14-9 15-17Z" />
      <path fill="var(--coral)" d="M10 21a11 11 0 1122 0 11 11 0 11-22 0Z" />
      <path fill="var(--paper)" d="M16 18v3m9-3v3m-7 4q3 3 5 0M21 39q-2-10 0-14 5-4 16-3Z" />
      <path fill="var(--sky)" d="M21 39q4-8 10-7l6-10Z" />
    </g>
    <g v-else-if="name === 'open'">
      <path fill="var(--sun)" d="M5 17h34v18l-17 6-17-6z" />
      <path fill="var(--coral)" d="M22 23v18l17-6V17Z" />
      <path fill="currentColor" d="M5 17l17-7 17 7-17 6Z" />
      <path fill="var(--paper)" d="M12 18l2-9 5 3 6-8 4 5 4-2-1 12-10 4Z" />
      <path fill="none" d="M21 20l-2-4m6 2 2-6" />
      <path fill="var(--sun)" d="M5 17l17 6-4 7-16-6zm34 0-17 6 5 7 15-6Z" />
    </g>
    <g v-else-if="name === 'tear'" transform="rotate(-20 22 22)" stroke-width="2.3">
      <path fill="var(--sky)" d="M3 10h38v8a4 4 0 000 8v8H3v-8a4 4 0 000-8Z" />
      <path d="M25 11v3m0 5v2m0 5v2m0 4v1m5-16h5m-5 5h5m-5 5h4" />
      <path fill="var(--paper)" d="M14 15l2.3 4.6 5 1-3.6 3.4.9 4.8-4.6-2.3-4.6 2.3.9-4.8-3.6-3.4 5-1Z" stroke-width="1.8" />
    </g>
    <g v-else-if="name === 'shaker'" stroke-width="2.2">
      <ellipse cx="22" cy="37" rx="14" ry="4" fill="var(--sky)" />
      <path fill="none" d="M22 36c13-4-13-2 0-6s-13-2 0-6M5 12l-2 5m33-9 4 5" />
      <path fill="var(--rose)" d="M10 17Q6 6 11 5l6 3q4-2 8-1l5-4q5 0 4 11c5 12-21 17-24 3Z" />
      <path fill="none" d="M16 15v2m11-4v2m-7 3q2 2 4-1" />
    </g>
    <g v-else stroke-width="2.3">
      <circle fill="var(--paper)" cx="26" cy="10" r="8" />
      <circle fill="var(--sky)" cx="26" cy="10" r="4" stroke-width="1.7" />
      <path d="M23 14l-6 9" />
      <path fill="var(--sun)" d="M17 14l4 8 10 1-7 7 2 10-9-5-9 5 2-10-7-7 10-1Z" />
      <path fill="none" d="M14 27v2m6-2v2m11-9 3 3m-1 5h5m-8 5 3 3" />
    </g>
  </svg>
</template>

<style scoped>
/* Printed inks belong to the little illustrations, independent of the desk finish. */
svg {
  --paper: #fffdf0;
  --coral: #ff7769;
  --sun: #ffda68;
  --sky: #91d5ff;
  --rose: #ffd3df;
  display: block;
  width: 100%;
  height: 100%;
  color: #1b304b;
  filter: drop-shadow(0 1.5px 2px rgb(27 48 75 / 12%));
}
:global([data-theme='dark']) svg {
  filter: drop-shadow(0 0 1.2px rgb(255 253 245 / 92%)) drop-shadow(0 0 0.6px rgb(255 253 245 / 95%))
    drop-shadow(0 2px 4px rgb(0 0 0 / 32%));
}
</style>
