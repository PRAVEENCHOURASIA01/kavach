self.onmessage = async ({data}) => {
  try {
    const response = await fetch('kavach.wasm')
    if (!response.ok) throw new Error('Could not load Kavach')
    const {instance} = await WebAssembly.instantiate(await response.arrayBuffer())
    const checker = instance.exports
    const bytes = new TextEncoder().encode(data)
    const start = checker.input(bytes.length)
    new Uint8Array(checker.memory.buffer, start, bytes.length).set(bytes)
    const length = checker.verify()
    const result = new Uint8Array(checker.memory.buffer, checker.output(), length)
    self.postMessage(new TextDecoder().decode(result))
  } catch (error) {
    self.postMessage('Not checked\n' + error.message + '. Retry or simplify your code.')
  }
}
