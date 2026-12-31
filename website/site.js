// Layer translucent curves at device resolution so the fine lines stay crisp.
const canvas = document.querySelector('canvas')
function draw() {
  const width = canvas.clientWidth
  const height = canvas.clientHeight
  const scale = Math.min(devicePixelRatio, 2)
  canvas.width = width * scale
  canvas.height = height * scale
  const ctx = canvas.getContext('2d')
  ctx.scale(width * scale, height * scale)
  const mobile = width < 800
  function ribbon(start, bend, end, colors, opacity) {
    const gradient = ctx.createLinearGradient(0, 0, 1, 0)
    colors.forEach((color, i) => gradient.addColorStop(i / (colors.length - 1), color))
    for (let i = 0; i < 420; i++) {
      const t = i / 420
      ctx.beginPath()
      ctx.moveTo(-.05, start + .34 * t)
      ctx.bezierCurveTo(.18, bend - .22 * t, .27, .94 + t * .12, .5, .87 + .06 * t)
      ctx.bezierCurveTo(.74, .8 + .23 * t, .82, end + .45 * t, 1.05, end - .12 + .28 * t)
      ctx.lineWidth = (i % 9 === 0 ? 1.5 : .85) / height
      ctx.strokeStyle = gradient
      ctx.globalAlpha = i % 9 === 0 ? .65 : opacity * (.5 + .5 * Math.cos(t * 10))
      ctx.stroke()
    }
  }
  ribbon(mobile ? .74 : .54, .97, mobile ? .77 : .55, ['#27dbff','#5b8fff','#d2fcff','#9183ff','#2666ff'], .44)
  ribbon(mobile ? .79 : .65, .77, mobile ? .83 : .73, ['#1735ef','#0087ff','#87ecff','#1260ff','#36d6ff'], .88)
  ribbon(.93, .91, .87, ['#efffff','#59beff','#d4fcff','#559dff','#eeeaff'], .85)
}
draw()
window.addEventListener('resize', draw)

const editor = document.querySelector('#editor')
const tabs = [...document.querySelectorAll('.tabs button')]
const examples = [editor.defaultValue, document.querySelector('#repair').content.textContent, 'fn double(n: Int) -> Int\n  requires 0 <= n <= 1000\n  ensures result == n * 2\n{ return n + 1 }']
const drafts = examples.slice()
const run = document.querySelector('#run')
let current = 0
let worker
let timer

function display(label, detail = '') {
  clearTimeout(timer)
  worker?.terminate()
  worker = null
  run.textContent = 'Run check'
  const status = document.querySelector('#status')
  status.textContent = label
  status.style.color = ({Failed:'#ff897f', Tested:'#76e6ae', 'Not checked':'#ffd992'})[label] || '#eff4ff'
  const output = document.querySelector('#detail')
  output.textContent = detail.trim()
  output.scrollTop = 0
}

function verify() {
  display('Checking…', 'Generating inputs and comparing the interpreter with WebAssembly.')
  run.textContent = 'Cancel'
  const task = new Worker('worker.js')
  worker = task
  task.onmessage = ({data}) => {
    if (worker !== task) return
    const [label, ...lines] = data.split('\n')
    display(label, lines.join('\n'))
  }
  task.onerror = () => {
    if (worker === task) display('Not checked', 'The checker stopped unexpectedly. Retry or simplify the program.')
  }
  timer = setTimeout(() => display('Not checked', 'Time limit reached. Try a smaller input range or fewer loops.'), 30000)
  task.postMessage(editor.value)
}
run.onclick = () => worker ? display('Cancelled') : verify()
editor.oninput = () => {
  drafts[current] = editor.value
  display('Edited', 'Run check to test this version.')
}
editor.onkeydown = event => {
  if ((event.ctrlKey || event.metaKey) && event.key === 'Enter') verify()
}
function selectExample(index) {
  current = index
  tabs.forEach((tab, i) => tab.setAttribute('aria-pressed', i === index))
  editor.value = drafts[index]
  editor.scrollTop = 0
  verify()
}
tabs.forEach((tab, index) => tab.onclick = () => selectExample(index))
document.querySelector('#reset').onclick = () => {
  drafts[current] = examples[current]
  selectExample(current)
}
verify()
document.querySelector('#copy').onclick = async function () {
  const commands = document.querySelector('#commands')
  try {
    await navigator.clipboard.writeText(commands.textContent)
    this.textContent = 'Copied'
  } catch {
    window.getSelection().selectAllChildren(commands)
    this.textContent = 'Selected'
  }
  setTimeout(() => this.textContent = 'Copy', 2000)
}
