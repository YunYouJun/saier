<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { useFileAccount } from '~/composables/useFileAccount'

const auth = useFileAccount()
const failed = ref(false)

onMounted(async () => {
  try {
    const path = await auth.complete()
    window.location.replace(path)
  }
  catch {
    history.replaceState(null, '', location.pathname)
    failed.value = true
  }
})
</script>

<template>
  <main>
    <p role="status">
      {{ failed ? '文件登录未完成，请返回画板重新连接账号。' : '正在连接云文件…' }}
    </p>
    <a v-if="failed" href="/">返回画板</a>
  </main>
</template>
