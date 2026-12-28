// yaho's window and what yaho does meanwhile. Nothing here touches the camera.
const $ = (id) => document.getElementById(id);

/* ---- the window: words and states of crates/yaho-window ---- */
const card = $('card');
if (card) {
  const words = {
    ask: 'Ready when you are', looking: 'Camera on, looking for you', yes: 'Welcome back', no: 'Face not recognised',
    nobody: 'No face seen, camera off', locked: 'Too many tries, use your password', password: 'Enter your password', checking: 'Checking your password',
  };
  // what yaho does meanwhile, and says
  const poses = {
    ask: ['asleep', 'zzz'], password: ['asleep', 'zzz'], checking: ['asleep', 'zzz'], looking: ['look', 'Hm, let me see'], yes: ['yaho', 'Yaho!'],
    no: ['puzzled', 'Have we met?'], nobody: ['searching', 'Hello? Anyone?'], locked: ['puzzled', 'Password, please'],
  };
  const tone = { looking: 'busy', yes: 'ok', no: 'error', locked: 'error' };
  const [face, status, go, other, pw, term, cancel] = ['face', 'status', 'go', 'other', 'pw', 'term', 'cancel'].map($);
  const [hero, bubble, after, soon, count, call] = ['hero', 'bubble', 'after', 'soon', 'count', 'call'].map($);
  let state = 'ask', typing = false, wrong = 0, locked = false, held = false, timer = 0;
  const later = (ms, then) => { clearTimeout(timer); timer = setTimeout(then, ms); };

  function set(next) {
    state = next;
    if (next === 'locked') { locked = true; typing = true; }
    face.dataset.state = next;
    card.dataset.tone = tone[next] ?? '';
    status.textContent = words[next];
    const busy = next === 'looking' || next === 'yes' || next === 'checking';
    pw.hidden = !typing;
    go.textContent = typing ? 'Unlock' : next === 'looking' ? 'Scanning' : next === 'yes' ? 'Done' : next === 'ask' ? 'Scan now' : 'Scan again';
    go.disabled = busy;
    other.textContent = typing ? 'Use face instead' : 'Use password instead';
    other.disabled = next === 'yes' || next === 'checking';
    other.hidden = locked;
    [hero.dataset.pose, bubble.textContent] = poses[next];
    call.disabled = busy;
    card.classList.remove('shake');
    if (next === 'no') requestAnimationFrame(() => card.classList.add('shake'));
  }

  // nobody has to put yaho to bed: the camera is off already, and it nods off by itself
  const doze = () => { [hero.dataset.pose, bubble.textContent] = poses.ask; };

  /** The window goes away as the real one does; the terminal says what came of it, until yaho sleeps again. */
  function leave(text, words) {
    // a button that is switched off lets go of the focus, so remember who had it
    const now = document.activeElement, inside = card.contains(now) || (held && now === document.body);
    held = false;
    card.classList.add('gone');
    term.innerHTML = '<b>$</b> sudo zypper dup\n';
    term.append(text);
    soon.textContent = words;
    after.hidden = false;
    call.disabled = false;
    if (inside) after.focus({ preventScroll: true });
    const tick = (left) => { count.textContent = left; later(1000, () => (left > 1 ? tick(left - 1) : reset(document.activeElement === after))); };
    tick(5);
  }
  function reset(focus) {
    clearTimeout(timer);
    after.hidden = true;
    card.classList.remove('gone');
    typing = locked = false;
    wrong = 0;
    set('ask');
    if (focus) go.focus({ preventScroll: true });
  }
  const opened = () => { set('yes'); later(1300, () => leave('Loading repository data...\nReading installed packages...\nNothing to do.', 'Camera off. Asleep again in')); };

  go.addEventListener('click', () => {
    const here = held = document.activeElement === go;
    if (typing) { set('checking'); return later(700, opened); }
    set('looking');
    later(2100, () => {
      const as = document.querySelector('[name=as]:checked').value;
      if (as === 'yes') return opened();
      set(as === 'no' && ++wrong >= 5 ? 'locked' : as);
      if (here) go.focus({ preventScroll: true });
      later(5000, doze);
    });
  });
  // the big button, and yaho itself for a mouse or a finger
  const wake = () => {
    if (call.disabled) return;
    reset();
    go.click();
  };
  call.addEventListener('click', wake);
  hero.querySelector('.poses').addEventListener('click', wake);
  other.addEventListener('click', () => { clearTimeout(timer); typing = !typing; set(typing ? 'password' : 'ask'); });
  const stop = () => { if (state === 'yes' || card.classList.contains('gone')) return; clearTimeout(timer); set('ask'); leave('Cancelled. Nothing was run.', 'Asking again in'); };
  cancel.addEventListener('click', stop);
  for (const button of [go, other, cancel, call]) button.disabled = false;
  card.addEventListener('keydown', (e) => { if (e.key === 'Escape') stop(); });
}

/* ---- the film: it plays while it is in view, and the little yaho in the list sits by the step being shown ---- */
const film = $('film');
if (film) {
  const still = matchMedia('(prefers-reduced-motion: reduce)'), play = $('play'), here = $('here'), steps = [...document.querySelectorAll('[data-at]')];
  let at = 0, wanted = !still.matches;
  const sit = () => { here.style.transform = `translateY(${steps[at].parentElement.offsetTop + (steps[at].offsetHeight - here.offsetHeight) / 2}px)`; };
  const toStep = (n) => {
    if (n === at) return;
    steps[at].parentElement.removeAttribute('aria-current');
    steps[(at = n)].parentElement.setAttribute('aria-current', 'true');
    here.classList.add('hop');
    sit();
  };
  const run = () => film.play().catch(() => {});
  film.controls = false;
  play.hidden = false;
  play.addEventListener('click', () => { wanted = film.paused; wanted ? run() : film.pause(); });
  for (const on of ['play', 'pause']) film.addEventListener(on, () => {
    play.toggleAttribute('data-on', !film.paused);
    play.setAttribute('aria-label', film.paused ? 'Play the film' : 'Pause the film');
  });
  film.addEventListener('timeupdate', () => { if (!film.seeking) toStep(steps.findLastIndex((b) => film.currentTime >= b.dataset.at - 0.05)); });
  steps.forEach((b, n) => {
    b.disabled = false;
    b.addEventListener('click', () => {
      toStep(n);
      film.currentTime = Number(b.dataset.at);
      wanted = true;
      run();
      film.scrollIntoView({ block: 'nearest', behavior: still.matches ? 'auto' : 'smooth' });
    });
  });
  new IntersectionObserver(([e]) => { e.isIntersecting ? wanted && run() : film.pause(); }, { threshold: 0.4 }).observe(film);
  addEventListener('resize', () => { here.classList.remove('hop'); sit(); });
  document.fonts.ready.then(sit);
}

$('copy')?.addEventListener('click', async ({ currentTarget: button }) => {
  try {
    await navigator.clipboard.writeText($('cmd').textContent);
    button.textContent = 'Copied';
  } catch {
    getSelection().selectAllChildren($('cmd'));
    button.textContent = 'Selected';
  }
  setTimeout(() => (button.textContent = 'Copy'), 2000);
});
