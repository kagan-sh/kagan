// @ts-check
const label = document.getElementById('count-label');
let count = 0;
document.getElementById('count')?.addEventListener('click', () => {
  count += 1;
  if (label) label.textContent = `Count ${count}`;
  window.kagan?.request({ type: 'count', value: count }).catch(() => {});
});
