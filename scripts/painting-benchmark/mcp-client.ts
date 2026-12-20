import type { ChildProcessWithoutNullStreams } from 'node:child_process'
import type { Interface } from 'node:readline'
import { spawn } from 'node:child_process'
import { appendFileSync, existsSync } from 'node:fs'
import { homedir, tmpdir } from 'node:os'
import { dirname, join, resolve } from 'node:path'
import process from 'node:process'
import { createInterface } from 'node:readline'

export interface McpClientOptions {
  bin?: string
  binArgs?: string[]
  width?: number
  height?: number
  projectPath: string
  autosave?: boolean
  timeoutMs?: number
  transcriptPath?: string | false
}

export interface McpCallResult {
  ok: boolean
  err?: string
  val?: unknown
  raw?: string
}

interface PendingRpc {
  resolve: (v: Record<string, unknown>) => void
  reject: (e: Error) => void
  timer: ReturnType<typeof setTimeout>
}

/** Minimal zero-dependency JSON-RPC 2.0 client for `saier-studio mcp-stdio`. */
export class SaierMcpClient {
  private proc: ChildProcessWithoutNullStreams
  private rl: Interface
  private nextId = 0
  private pending = new Map<number, PendingRpc>()
  private stderrChunks: string[] = []
  private closed = false
  private closeError: Error | null = null
  private timeoutMs: number
  private transcriptPath: string | null

  constructor(options: McpClientOptions) {
    const defaultBin = join(homedir(), '.cargo', 'bin', process.platform === 'win32' ? 'saier-studio.exe' : 'saier-studio')
    const bin = options.bin ?? process.env.SAIER_STUDIO_BIN ?? defaultBin
    const width = String(options.width ?? 768)
    const height = String(options.height ?? 768)
    this.timeoutMs = options.timeoutMs ?? 60_000
    const projectDir = dirname(resolve(options.projectPath))
    if (options.transcriptPath === false) {
      this.transcriptPath = null
    }
    else if (typeof options.transcriptPath === 'string') {
      this.transcriptPath = options.transcriptPath
    }
    else if (existsSync(projectDir) && projectDir !== resolve(tmpdir())) {
      this.transcriptPath = join(projectDir, 'mcp-calls.jsonl')
    }
    else {
      this.transcriptPath = null
    }
    const args = [...(options.binArgs ?? []), 'mcp-stdio', '--width', width, '--height', height, '--project', options.projectPath]
    if (options.autosave !== false)
      args.push('--autosave')

    this.proc = spawn(bin, args, { stdio: ['pipe', 'pipe', 'pipe'] })
    this.proc.stderr.setEncoding('utf8')
    this.proc.stderr.on('data', (chunk: string) => {
      this.stderrChunks.push(chunk)
    })
    this.proc.on('error', (err) => {
      this.failAll(new Error(`saier-studio spawn error: ${err.message}`))
    })
    this.proc.stdin.on('error', (err) => {
      this.failAll(new Error(`saier-studio stdin error: ${err.message}`))
    })
    this.proc.stdout.on('error', (err) => {
      this.failAll(new Error(`saier-studio stdout error: ${err.message}`))
    })

    this.rl = createInterface({ input: this.proc.stdout, crlfDelay: Infinity })
    this.rl.on('line', (line) => {
      const trimmed = line.trim()
      if (!trimmed)
        return
      let msg: Record<string, unknown>
      try {
        msg = JSON.parse(trimmed) as Record<string, unknown>
      }
      catch {
        return
      }
      const id = msg.id
      if (typeof id === 'number') {
        const waiter = this.pending.get(id)
        if (waiter) {
          clearTimeout(waiter.timer)
          this.pending.delete(id)
          waiter.resolve(msg)
        }
      }
    })

    this.proc.on('close', (code) => {
      const detail = this.stderrChunks.join('').slice(0, 2000)
      this.failAll(new Error(`saier-studio exited (code=${code ?? 'null'}): ${detail}`))
    })
  }

  private failAll(err: Error): void {
    this.closed = true
    if (!this.closeError)
      this.closeError = err
    for (const [, waiter] of this.pending) {
      clearTimeout(waiter.timer)
      waiter.reject(err)
    }
    this.pending.clear()
  }

  private sendRaw(payload: Record<string, unknown>): void {
    if (this.closed)
      throw this.closeError ?? new Error('MCP client already closed')
    this.proc.stdin.write(`${JSON.stringify(payload)}\n`)
  }

  private rpc(method: string, params: Record<string, unknown>, timeoutMs = this.timeoutMs): Promise<Record<string, unknown>> {
    if (this.closed)
      return Promise.reject(this.closeError ?? new Error('MCP client already closed'))
    const id = ++this.nextId
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        if (!this.pending.delete(id))
          return
        reject(new Error(`MCP RPC timeout after ${timeoutMs}ms (${method})`))
      }, timeoutMs)
      this.pending.set(id, { resolve, reject, timer })
      try {
        this.sendRaw({ jsonrpc: '2.0', id, method, params })
      }
      catch (err) {
        clearTimeout(timer)
        this.pending.delete(id)
        reject(err instanceof Error ? err : new Error(String(err)))
      }
    })
  }

  /** Perform the MCP initialize handshake. Must be awaited before calling tools. */
  async init(): Promise<void> {
    const msg = await this.rpc('initialize', {
      protocolVersion: '2025-06-18',
      capabilities: {},
      clientInfo: { name: 'saier-painting-benchmark', version: '1.0' },
    })
    if (msg.error)
      throw new Error(`MCP initialize failed: ${JSON.stringify(msg.error).slice(0, 400)}`)
    this.sendRaw({ jsonrpc: '2.0', method: 'notifications/initialized', params: {} })
  }

  private recordCall(entry: { tool: string, arguments: Record<string, unknown>, ok: boolean, err?: string }): void {
    if (!this.transcriptPath)
      return
    try {
      appendFileSync(this.transcriptPath, `${JSON.stringify({ type: 'mcp_tool_call', ...entry })}\n`, 'utf8')
    }
    catch {
      // best-effort audit transcript logging
    }
  }

  /** Invoke a single MCP tool and parse its JSON/text or base64 image payload. */
  async call(name: string, args: Record<string, unknown>): Promise<McpCallResult> {
    const msg = await this.rpc('tools/call', { name, arguments: args })
    if (msg.error) {
      const err = JSON.stringify(msg.error).slice(0, 400)
      this.recordCall({ tool: name, arguments: args, ok: false, err })
      return { ok: false, err }
    }
    const result = (msg.result ?? {}) as {
      isError?: boolean
      content?: Array<{ text?: string, data?: string }>
    }
    const content = result.content?.[0] ?? {}
    if (result.isError) {
      const err = String(content.text ?? 'Unknown MCP tool error').slice(0, 500)
      this.recordCall({ tool: name, arguments: args, ok: false, err })
      return { ok: false, err }
    }
    this.recordCall({ tool: name, arguments: args, ok: true })
    if (typeof content.text === 'string') {
      try {
        return { ok: true, val: JSON.parse(content.text) }
      }
      catch {
        return { ok: true, val: content.text }
      }
    }
    return { ok: true, raw: content.data }
  }

  /** Close stdin and wait briefly for clean shutdown. */
  async close(): Promise<void> {
    if (!this.closed) {
      this.proc.stdin.end()
      await new Promise<void>((resolve) => {
        const timer = setTimeout(() => {
          if (!this.closed)
            this.proc.kill('SIGTERM')
          resolve()
        }, 3000)
        this.proc.once('close', () => {
          clearTimeout(timer)
          resolve()
        })
      })
    }
    this.rl.close()
  }
}
