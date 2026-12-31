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

const steps = [
  ['Failed', '#ff897f', 'For 0.01 split in two, the function returned [0.01, 0.01]. The payments add up to 0.02. Expected 0.01.', 'See the repair ›',
   '<em>let</em> base = round(total / parts, 2, <mark>half_up</mark>)\n<em>for</em> i in 0..parts {\n  push(payments, base)\n}'],
  ['Tested', '#76e6ae', 'The repaired function returned [0.01, 0.00]. All rules passed on 10,000 inputs. WebAssembly matched the interpreter on every one.', 'Try weakening the rule ›',
   '<em>let</em> base = round(total / parts, 2, <mark>down</mark>)\n<em>var</em> remaining = total - base * parts\n<em>for</em> i in 0..parts {\n  <em>if</em> remaining > 0.00 {\n    push(payments, base + 0.01)\n    remaining = remaining - 0.01\n  } <em>else</em> {\n    push(payments, base)\n  }\n}'],
  ['Not checked', '#ffd992', 'Kavach blocked the unsigned rule change. A nonnegative sum would allow overcharging. Restore the approved rule or request human review.', 'Restart demo ›',
   '<mark>− sum(payment in result: payment) == total</mark>\n+ sum(payment in result: payment) >= 0']
]
const tabs = document.querySelectorAll('.tabs button')
function show(index) {
  const [label, color, description, action, snippet] = steps[index]
  tabs.forEach((tab, i) => tab.setAttribute('aria-pressed', i === index))
  const status = document.querySelector('#status')
  status.textContent = label
  status.style.color = color
  document.querySelector('#detail').textContent = description
  document.querySelector('#code').innerHTML = '<em>fn</em> split_payment(…)\n  <em>ensures</em> "payments add up to the invoice total":\n' +
    (index === 2 ? snippet : '    sum(payment in result: payment) == total\n\n' + snippet)
  const next = document.querySelector('#next')
  next.textContent = action
  next.onclick = () => show((index + 1) % steps.length)
}
tabs.forEach((button, index) => button.onclick = () => show(index))
show(0)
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
