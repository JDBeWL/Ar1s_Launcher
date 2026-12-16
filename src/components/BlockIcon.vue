<script setup lang="ts">
defineProps<{ type: string }>();
</script>

<template>
  <svg
    viewBox="0 0 40 44"
    class="block-icon"
    :class="{ grass: type === 'release', sand: type === 'snapshot' }"
    aria-hidden="true"
  >
    <path fill="#a37053" d="M1 11 20 21V43L1 33Z" />
    <path fill="#684739" d="M39 11 20 21V43L39 33Z" />
    <g transform="matrix(1 .526 0 1 1 11)">
      <path fill="#875640" d="M0 13h4v4H0zm7-4h4v4H7zm5 7h5v4h-5zM4 18h3v4H4z" />
      <path fill="#c58b63" d="M4 13h3v3H4zm11-3h4v4h-4z" />
      <path fill="var(--side)" d="M0 0h19v9h-5V7h-4v4H6V8H3v2H0Z" />
    </g>
    <g transform="matrix(1 -.526 0 1 20 21)">
      <path fill="#875e44" d="M0 11h5v4H0zm5 5h4v5H5zm8-5h4v4h-4z" />
      <path fill="#51392f" d="M8 10h4v4H8zm5 8h6v4h-6z" />
      <path fill="var(--shadow)" d="M0 0h19v8h-4v3h-4V7H6v3H3V8H0Z" />
    </g>
    <path fill="var(--top)" d="M1 11 20 1l19 10-19 10Z" />
    <path fill="var(--side)" opacity=".6" d="m9 11 4-2 4 2-4 2zm11-5 4-2 4 2-4 2zm2 9 4-2 4 2-4 2z" />
    <path fill="white" opacity=".34" d="m13 7 4-2 4 2-4 2zm4 10 4-2 4 2-4 2zm10-7 4-2 4 2-4 2z" />
  </svg>
</template>

<style scoped>
.block-icon {
  display: block;
  flex: none;
  --top: #e2f4ff;
  --side: #a7d2ef;
  --shadow: #759eca;
}

.grass {
  --top: #95d964;
  --side: #62ae4b;
  --shadow: #388347;
}

.sand {
  --top: #ffdc83;
  --side: #eca654;
  --shadow: #bd7436;
}
</style>
