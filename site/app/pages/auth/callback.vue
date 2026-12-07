<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { useYunlefunAuth } from '~/composables/useYunlefunAuth'
import { formatAuthFailureMessage } from '~/utils/yunlefunIdentity'

const auth = useYunlefunAuth()
const failed = ref(false)
const errorText = ref('')

onMounted(async () => {
  try {
    const result = await auth.completeCallback()
    if (result?.ok) {
      window.location.replace(result.returnTo || '/')
      return
    }
    if (result && !result.ok && result.silent) {
      window.location.replace(result.returnTo || '/')
      return
    }

    history.replaceState(null, '', location.pathname)
    failed.value = true
    errorText.value = result && !result.ok
      ? formatAuthFailureMessage(result.error, result.errorDescription) || '登录未完成，请返回画板重试。'
      : '登录未完成，请返回画板重试。'
  }
  catch {
    history.replaceState(null, '', location.pathname)
    failed.value = true
    errorText.value = '登录未完成，请返回画板重试。'
  }
})
</script>

<template>
  <main class="saier-auth-callback">
    <div class="saier-auth-callback__card" role="status" aria-live="polite">
      <p class="saier-auth-callback__message">
        {{ failed ? errorText : '正在完成云乐坊账号登录…' }}
      </p>
      <a v-if="failed" href="/" class="saier-auth-callback__link">
        返回画板
      </a>
    </div>
  </main>
</template>

<style scoped>
.saier-auth-callback {
  display: flex;
  min-height: 100vh;
  align-items: center;
  justify-content: center;
  padding: 24px;
  background: var(--saier-color-app-background);
  color: var(--saier-color-text);
}

.saier-auth-callback__card {
  display: flex;
  max-width: 360px;
  flex-direction: column;
  align-items: center;
  gap: 12px;
  padding: 24px 28px;
  border: 1px solid var(--saier-color-border);
  border-radius: 12px;
  background: var(--saier-color-panel);
  text-align: center;
}

.saier-auth-callback__message {
  margin: 0;
  font-size: 14px;
  line-height: 1.6;
}

.saier-auth-callback__link {
  padding: 6px 14px;
  border-radius: 8px;
  background: var(--saier-color-accent);
  color: var(--saier-color-on-accent);
  font-size: 13px;
  font-weight: 500;
  text-decoration: none;
}
</style>
