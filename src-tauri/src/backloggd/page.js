// GameLobbies's reader for Backloggd pages (src-tauri/src/backloggd). Rust runs it with
// WebView2's ExecuteScript as `(<this file>)(op, arg)`, where `op` and `arg` are JSON values,
// and treats whatever comes back as untrusted. It returns plain data only: no page text, no
// form values other than the day dialog's hours and minutes, nothing from the login page.
// Every selector GameLobbies relies on is in SEL.
(function (op, arg) {
  'use strict';

  var SEL = {
    genuine: '#nav-bar-search, .nav-bar-search, [id^="nav-bar-search"], [class*="nav-bar-search"], meta[name="csrf-token"]',
    welcomeUser: '#welcome-banner a[href^="/u/"]',
    login: '#user_login',
    consentRoot: '.fc-consent-root',
    consentDecline: '.fc-cta-do-not-consent',
    logButton: '.side-section .d-none.d-md-flex .log-editor-btn',
    baseLink: ".side-section p a[href^='/games/']",
    editor: '#journal-game-modal',
    journalTab: '#journal-nav',
    jumpToday: '#jump-to-today',
    monthPrev: '#month-prev',
    anyDay: 'td.fc-daygrid-day[data-date]:not(.fc-day-other)',
    event: '.fc-event',
    dialog: '#playthrough-modal-content',
    hours: '#play_date_hours',
    minutes: '#play_date_minutes',
    startBox: '#is_start_session',
    startLabel: "label[for='is_start_session']",
    update: '#play-date-update',
    startedOn: '#started-on-datepicker',
    save: '#btn-save-log',
    // Path part of the request that fills the day dialog.
    dialogRequest: '/open-date-modal/',
    // The editor's status switches: four checkboxes, each with a label that is clicked.
    // "Played" stands for every finished status (Completed, Shelved, ...).
    toggles: {
      played: '#play_toggle_checkbox',
      playing: '#playing_toggle_checkbox',
      backlog: '#backlog_toggle_checkbox',
      wishlist: '#wishlist_toggle_checkbox'
    },
    // Fallback when those change. Places the status control may be; the search below also looks at every control in the
    // editor whose own label is exactly a status word.
    statusCandidates: [
      '[data-status]',
      '[data-play-type]',
      '.play-type-btn',
      '.status-btn',
      '.journal-status button',
      'input[type="radio"][name*="status"]',
      'input[type="radio"][name*="play_type"]'
    ],
    controls: 'button, a, label, input[type="radio"], input[type="checkbox"], [role="button"], [role="tab"], [role="radio"], [role="menuitem"]'
  };
  var STATUS_WORDS = ['Playing', 'Played', 'Completed', 'Retired', 'Shelved', 'Abandoned', 'Backlog', 'Wishlist'];
  var DAY = /^\d{4}-\d{2}-\d{2}$/;
  var LOADS = '__gameLobbiesDialogLoads';

  function one(selector, root) {
    return (root || document).querySelector(selector);
  }

  function shown(el) {
    if (!el || !el.isConnected || el.getClientRects().length === 0) return false;
    var style = getComputedStyle(el);
    return style.visibility !== 'hidden' && style.display !== 'none';
  }

  function dayCell(day) {
    if (typeof day !== 'string' || !DAY.test(day)) return null;
    return one("td.fc-daygrid-day[data-date='" + day + "']:not(.fc-day-other)");
  }

  function label(el) {
    var text = el.getAttribute('aria-label') || '';
    if (!text && el.tagName === 'INPUT') {
      var own = el.labels && el.labels.length ? el.labels[0] : null;
      text = own ? own.textContent : '';
    }
    if (!text) text = el.textContent || '';
    return String(text).replace(/\s+/g, ' ').trim();
  }

  // The element a status control is: a label stands for its input.
  function control(el) {
    if (el.tagName === 'LABEL' && el.control) return el.control;
    return el;
  }

  function on(el) {
    var attr = function (name) { return el.getAttribute(name) === 'true'; };
    if (el.checked === true || attr('aria-pressed') || attr('aria-checked') || attr('aria-selected')) return true;
    var cls = typeof el.className === 'string' ? el.className : '';
    return /(^|\s)(active|selected|checked)(\s|$)/.test(cls);
  }

  // Status controls of the open editor, by exact status word.
  function statusControls() {
    var editor = one(SEL.editor);
    var found = [];
    if (!shown(editor)) return found;
    var seen = [];
    var nodes = [];
    SEL.statusCandidates.concat([SEL.controls]).forEach(function (selector) {
      editor.querySelectorAll(selector).forEach(function (el) { nodes.push(el); });
    });
    nodes.forEach(function (el) {
      var word = label(el);
      if (STATUS_WORDS.indexOf(word) < 0) return;
      var ctl = control(el);
      if (seen.indexOf(ctl) >= 0) return;
      // A control inside another control with the same word is the same control.
      for (var i = 0; i < found.length; i++) {
        if (found[i].word === word && (found[i].el.contains(ctl) || ctl.contains(found[i].el))) return;
      }
      seen.push(ctl);
      found.push({ word: word, el: ctl, click: el });
    });
    return found;
  }

  // The four status switches of the open editor, or null unless every one is there: only then
  // does "none is on" prove that the game has no status.
  function toggles() {
    var editor = one(SEL.editor);
    if (!shown(editor)) return null;
    var found = {};
    for (var word in SEL.toggles) {
      var all = editor.querySelectorAll(SEL.toggles[word]);
      if (all.length !== 1 || all[0].type !== 'checkbox') return null;
      found[word] = all[0];
    }
    return found;
  }

  function statusRead() {
    var counts = {};
    var active = [];
    var exact = toggles();
    if (exact) {
      for (var word in exact) {
        counts[word] = 1;
        if (exact[word].checked) active.push(word);
      }
      return { known: true, counts: counts, active: active };
    }
    statusControls().forEach(function (c) {
      var w = c.word.toLowerCase();
      counts[w] = (counts[w] || 0) + 1;
      var labelled = c.el.labels && c.el.labels.length ? c.el.labels[0] : null;
      if (on(c.el) || (labelled && on(labelled))) active.push(w);
    });
    return { known: false, counts: counts, active: active };
  }

  function playingTarget() {
    var exact = toggles();
    if (exact) {
      var own = exact.playing.labels && exact.playing.labels.length ? exact.playing.labels[0] : null;
      return shown(own) ? own : exact.playing;
    }
    var playing = statusControls().filter(function (c) { return c.word === 'Playing'; });
    if (playing.length !== 1) return null;
    var c = playing[0];
    if (shown(c.el)) return c.el;
    var labelled = c.el.labels && c.el.labels.length ? c.el.labels[0] : null;
    return shown(labelled) ? labelled : (shown(c.click) ? c.click : null);
  }

  function target(name, a) {
    switch (name) {
      case 'consentDecline': return one(SEL.consentDecline);
      case 'logButton': return one(SEL.logButton);
      case 'journalTab': return one(SEL.journalTab);
      case 'jumpToday': return one(SEL.jumpToday);
      case 'monthPrev': return one(SEL.monthPrev);
      case 'day': return dayCell(a && a.day);
      case 'startLabel': return one(SEL.startLabel);
      case 'update': return one(SEL.update);
      case 'save': return one(SEL.save);
      case 'playing': return playingTarget();
      default: return null;
    }
  }

  // An element as structure only (tag, id, classes), for the log. No text.
  function describe(el) {
    var clean = function (s) { return String(s).replace(/[^A-Za-z0-9_-]/g, '').slice(0, 40); };
    var classes = typeof el.className === 'string' ? el.className.split(/\s+/).filter(Boolean).slice(0, 4).map(clean) : [];
    return [clean(el.tagName.toLowerCase()), clean(el.id || '')].concat(classes);
  }

  function rect(a) {
    var el = target(a && a.name, a);
    if (!el) return { found: false, why: 'missing' };
    if (!shown(el)) return { found: false, why: 'hidden' };
    el.scrollIntoView({ block: 'center', inline: 'nearest', behavior: 'instant' });
    var r = el.getBoundingClientRect();
    var x = r.left + r.width / 2;
    var y = r.top + r.height / 2;
    // The click lands on whatever is on top at that point: it must be the element itself.
    var hit = document.elementFromPoint(x, y);
    if (!hit) return { found: false, why: 'outside' };
    if (hit !== el && !el.contains(hit)) return { found: false, why: 'covered', by: describe(hit) };
    return {
      found: true,
      x: x,
      y: y,
      w: r.width,
      h: r.height,
      vw: window.innerWidth,
      vh: window.innerHeight
    };
  }

  function probe() {
    var root = one(SEL.consentRoot);
    var consent = 'none';
    if (shown(root)) consent = shown(one(SEL.consentDecline)) ? 'decline' : 'blocked';
    var link = one(SEL.welcomeUser);
    var user = null;
    if (link) {
      var m = /^\/u\/([A-Za-z0-9_.-]{1,40})\/?$/.exec(link.getAttribute('href') || '');
      user = m ? m[1] : null;
    }
    return {
      genuine: !!one(SEL.genuine),
      consent: consent,
      signedIn: !!link,
      user: user,
      login: !!one(SEL.login),
      path: String(location.pathname).slice(0, 200),
      visible: String(document.visibilityState),
      ready: String(document.readyState)
    };
  }

  function game() {
    var links = [];
    document.querySelectorAll(SEL.baseLink).forEach(function (a) {
      var href = a.getAttribute('href') || '';
      if (links.length < 3 && /^\/games\/[a-z0-9-]{1,100}\/?$/.test(href)) links.push(href);
    });
    return { logButton: shown(one(SEL.logButton)), baseLinks: links };
  }

  function editor() {
    var started = one(SEL.startedOn);
    var value = '';
    if (started) value = 'value' in started ? String(started.value || '') : String(started.textContent || '');
    return {
      open: shown(one(SEL.editor)),
      // The site shows the editor's empty frame first and fills it in afterwards.
      filled: shown(one(SEL.journalTab)) && !!one(SEL.save),
      // A missing start-date field counts as "not empty".
      startedOnEmpty: !!started && value.trim() === '',
      status: statusRead()
    };
  }

  function calendar(a) {
    var day = a && a.day;
    var cell = dayCell(day);
    var earlier = false;
    var any = false;
    var months = [];
    var entries = [];
    document.querySelectorAll(SEL.anyDay).forEach(function (td) {
      var d = td.getAttribute('data-date') || '';
      if (!DAY.test(d)) return;
      var month = d.slice(0, 7);
      if (months.indexOf(month) < 0) months.push(month);
      if (one(SEL.event, td)) {
        any = true;
        if (entries.length < 62) entries.push(d);
        if (typeof day === 'string' && d < day) earlier = true;
      }
    });
    return {
      // The days of the month shown that have an entry.
      entryDays: entries,
      ready: shown(one(SEL.anyDay)),
      // The month shown: the one month of its own days, or null when that can't be told.
      month: months.length === 1 ? months[0] : null,
      anyEntry: any,
      target: shown(cell),
      targetEntry: !!(cell && one(SEL.event, cell)),
      earlierEntry: earlier
    };
  }

  // Counts finished requests that fill the day dialog (installed once per page).
  function watch() {
    var state = window[LOADS];
    if (!state) {
      state = { n: 0, ok: true };
      Object.defineProperty(window, LOADS, { value: state });
      try {
        new PerformanceObserver(function (list) {
          list.getEntries().forEach(function (e) {
            if (String(e.name).indexOf(SEL.dialogRequest) >= 0) state.n++;
          });
        }).observe({ type: 'resource', buffered: true });
      } catch (e) {
        state.ok = false;
      }
    }
    return { loads: state.n, ok: state.ok };
  }

  function dialog() {
    var root = one(SEL.dialog);
    var box = one(SEL.startBox);
    var hours = one(SEL.hours);
    var minutes = one(SEL.minutes);
    var state = window[LOADS];
    return {
      open: shown(root) && !!hours && !!minutes,
      hours: hours ? String(hours.value || '').slice(0, 10) : '',
      minutes: minutes ? String(minutes.value || '').slice(0, 10) : '',
      startPresent: !!box,
      startDisabled: !!(box && box.disabled),
      startChecked: !!(box && box.checked),
      loads: state ? state.n : 0
    };
  }

  // Empties a dialog field and gives it the focus, for the text typed next.
  function clear(a) {
    var el = a && a.field === 'hours' ? one(SEL.hours) : a && a.field === 'minutes' ? one(SEL.minutes) : null;
    if (!el || !shown(one(SEL.dialog))) return { ok: false };
    el.focus();
    el.value = '';
    el.dispatchEvent(new Event('input', { bubbles: true }));
    return { ok: document.activeElement === el };
  }

  // The editor's controls as structure only (tag, id, classes, attribute names), for the log
  // when the status control could not be identified. No text, no values.
  function structure() {
    var editor = one(SEL.editor);
    var out = [];
    var form = { method: false, actionId: false, remove: false };
    if (!editor) return { items: out, form: form };
    // What could later prove a log exists (yes/no only; never the action itself or an id).
    var f = editor.querySelector('form');
    if (f) {
      form.method = !!f.querySelector('input[type="hidden"][name="_method"]');
      form.actionId = /\/\d+\/?$/.test(String(f.getAttribute('action') || '').split('?')[0]);
    }
    editor.querySelectorAll(SEL.controls).forEach(function (el) {
      var word = label(el).toLowerCase();
      if (el.getAttribute('data-method') === 'delete' || word === 'delete' || word === 'delete log') form.remove = true;
    });
    var clean = function (s) { return String(s).replace(/[^A-Za-z0-9_-]/g, '').slice(0, 40); };
    editor.querySelectorAll(SEL.controls + ', select, [data-status], [data-play-type]').forEach(function (el) {
      if (out.length >= 60) return;
      var classes = typeof el.className === 'string' ? el.className.split(/\s+/).filter(Boolean).slice(0, 8).map(clean) : [];
      var attrs = [];
      for (var i = 0; i < el.attributes.length && attrs.length < 12; i++) {
        var n = el.attributes[i].name;
        if (n !== 'id' && n !== 'class') attrs.push(clean(n));
      }
      out.push({ tag: clean(el.tagName.toLowerCase()), id: clean(el.id || ''), classes: classes, attrs: attrs });
    });
    return { items: out, form: form };
  }

  try {
    switch (op) {
      case 'probe': return probe();
      case 'rect': return rect(arg);
      case 'game': return game();
      case 'editor': return editor();
      case 'calendar': return calendar(arg);
      case 'watch': return watch();
      case 'dialog': return dialog();
      case 'clear': return clear(arg);
      case 'structure': return structure();
      default: return { error: 'op' };
    }
  } catch (e) {
    return { error: 'script' };
  }
})
