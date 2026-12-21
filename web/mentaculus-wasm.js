// Mentaculus WASM loader — the ADR-0051 shell's shared binding layer.
// Plain script (no modules): the page loads it via <script>, the
// SharedWorker via importScripts. Defines `MentaculusWasm` on the global.
//
// One module, two instantiations (ADR-0051 decision 1): the worker hosts the
// machine session (ment_session_*), each window hosts the compositor
// (ment_compositor_*) — the same Rust rasterizer the goldens pin, so
// browser conformance is by construction.
//
// The ABI (src/web.rs) is hand-rolled extern "C": strings go in as
// (ptr, len) via ment_alloc; string/array returns stage in an output buffer
// and come back as (ment_out_ptr, length). The host's substrate imports
// (env.ment_host_*) are supplied by the caller. uuid's two JS imports
// (__wbg_getRandomValues, __wbg_now) are shimmed by name prefix; the
// wasm-bindgen runtime machinery that bindgen's post-pass would normally
// rewrite away (externref table helpers) is stubbed loudly — no code path in
// this shell crosses a JS value boundary, and if one ever does, the stub
// throws rather than lying.

(function (global) {
  'use strict';

  const decoder = new TextDecoder();
  const encoder = new TextEncoder();
  /// The hand-rolled ABI revision this loader speaks (src/web.rs). A stale
  /// wasm module would otherwise misread the boot arguments; refuse it
  /// loudly at load instead.
  const EXPECTED_ABI = 2;

  /// One instantiated module plus its typed wrappers. `hostEnv` supplies the
  /// substrate imports (env.ment_host_init/append/truncate) — the worker's
  /// are storage-backed; the window's are never called (stubs). The audio
  /// seam (env.ment_host_audio, ADR-0174) is the worker's fan-out; the
  /// window's is a stub too — no window runs a machine.
  /// `urlOrBytes`: a URL (fetch) or raw bytes (node smoke tooling).
  async function load(urlOrBytes, hostEnv) {
    const bytes =
      typeof urlOrBytes === 'string'
        ? await fetch(urlOrBytes).then((r) => {
            if (!r.ok) throw new Error(`fetching ${urlOrBytes}: ${r.status}`);
            return r.arrayBuffer();
          })
        : urlOrBytes;
    const module = await WebAssembly.compile(bytes);

    // The import object is env-only — verify before instantiate so a
    // dependency bump that adds non-env imports fails loudly at load instead
    // of mysteriously at call time.
    const env = {};
    for (const name of ['ment_host_init', 'ment_host_append', 'ment_host_truncate', 'ment_host_panic', 'ment_host_random', 'ment_host_now', 'ment_host_audio']) {
      if (typeof hostEnv[name] !== 'function') {
        throw new Error(`MentaculusWasm.load: missing host import env.${name}`);
      }
      env[name] = hostEnv[name];
    }
    for (const imp of WebAssembly.Module.imports(module)) {
      if (imp.module === 'env') continue;
      throw new Error(
        `unexpected wasm import: ${imp.module}.${imp.name} — the shell's ABI is env-only ` +
          '(no JS values cross it; see src/ids.rs for the entropy seam)',
      );
    }
    const instance = await WebAssembly.instantiate(module, { env });
    const abi =
      typeof instance.exports.ment_abi_version === 'function'
        ? instance.exports.ment_abi_version()
        : null;
    if (abi !== EXPECTED_ABI) {
      throw new Error(
        `MentaculusWasm.load: ABI ${abi === null ? 'missing' : abi}, expected ${EXPECTED_ABI} ` +
          '— rebuild the WASM core (web/build.sh)',
      );
    }
    return new Bound(instance);
  }

  class Bound {
    constructor(instance) {
      this.exports = instance.exports;
      this.memory = instance.exports.memory;
    }

    // ---- memory ----------------------------------------------------------

    readStr(ptr, len) {
      return decoder.decode(new Uint8Array(this.memory.buffer, ptr, len));
    }

    /// Copy bytes OUT of WASM memory (an import's pointer argument — copy
    /// before anything else can grow the memory).
    readBytes(ptr, len) {
      return new Uint8Array(this.memory.buffer, ptr, len).slice(0);
    }

    /// Copy bytes into WASM memory: [ptr, len]; ment_free when consumed.
    writeBytes(bytes) {
      const ptr = this.exports.ment_alloc(bytes.length || 1);
      if (bytes.length) {
        new Uint8Array(this.memory.buffer, ptr, bytes.length).set(bytes);
      }
      return [ptr, bytes.length];
    }

    writeStr(s) {
      return this.writeBytes(encoder.encode(s));
    }

    /// The staged output, copied out — call right after the export that
    /// returned the length (the next stage may reallocate the buffer).
    takeStaged(len) {
      const ptr = this.exports.ment_out_ptr();
      if (!ptr || !len) return new Uint8Array(0);
      return new Uint8Array(this.memory.buffer, ptr, len).slice(0);
    }

    takeStagedStr(len) {
      return len ? decoder.decode(this.takeStaged(len)) : '';
    }

    readError() {
      const len = this.exports.ment_error_len();
      return len ? this.takeStagedStr(len) : null;
    }

    // ---- the machine session (worker side) --------------------------------

    /// Boot a session over the stored log bytes (empty = fresh machine).
    /// The boot sources come in as a JSON bundle of named texts (ADR-0230):
    /// `{ stdlib: [{ path, text }, ...], demo: { path, text } }`, fetched
    /// live by the caller from the serving origin — the wasm core refuses a
    /// missing source loudly. Throws with the staged error when the boot
    /// fails.
    session(logBytes, sources, dev) {
      const x = this.exports;
      const [ptr, len] = this.writeBytes(logBytes);
      const [bptr, blen] = this.writeStr(JSON.stringify(sources));
      const sptr = x.ment_session_new(ptr, len, bptr, blen, dev ? 1 : 0);
      x.ment_free(ptr, len);
      x.ment_free(bptr, blen);
      if (!sptr) throw new Error(this.readError() || 'session boot failed');
      // Every closure below must close over **sptr** — the session pointer —
      // NOT the outer `ptr` (the freed input buffer): dereferencing that as a
      // Session reads freed memory, and every downstream symptom (garbage
      // log lengths, OOB traps mid-serialization) was exactly that.
      return {
        ptr: sptr,
        free: () => x.ment_session_free(sptr),
        root: () => x.ment_root(sptr),
        plane: () => x.ment_plane(sptr),
        messages: () => {
          const n = x.ment_messages(sptr);
          return this.takeStagedStr(n);
        },
        render: () => {
          const n = x.ment_render(sptr);
          return this.takeStagedStr(n);
        },
        // The wake trigger (ADR-0231): one non-transaction render pass at the
        // given Unix second; returns the delta batch JSON. The Worker's timer
        // calls this while a presented view subscribes.
        wake: (unixSecs) => {
          const n = x.ment_wake(sptr, unixSecs);
          return this.takeStagedStr(n);
        },
        // The assembled wake interval in ms (0 = no subscription; the Worker
        // disarms its timer).
        tickMs: () => x.ment_tick_ms(sptr),
        deliverBatch: (eventsJson) => {
          const [p, l] = this.writeStr(eventsJson);
          const n = x.ment_deliver_batch(sptr, p, l);
          x.ment_free(p, l);
          return this.takeStagedStr(n);
        },
        resize: (w, h) => this.takeStagedStr(x.ment_resize(sptr, w, h)),
        // The external layer toggle (ADR-0076): the shell's inspector chord.
        // layer 0 = board, 1 = chrome. Returns the delta batch JSON (the
        // worker broadcasts it to every window).
        layerToggle: (layer) => this.takeStagedStr(x.ment_layer_toggle(sptr, layer)),
        // The spring-loaded select (ADR-0084): the shell's held-Control
        // chord. on = 1 opens select mode for the gesture's duration, 0
        // closes it. Returns the delta batch JSON (the worker broadcasts it
        // to every window).
        springSelect: (on) => this.takeStagedStr(x.ment_spring_select(sptr, on)),
        // The morph frames' rects, canvas-relative JSON — the test driver's
        // locator hook (testing.md). Re-read after every applied batch; the
        // worker ships it alongside the deltas it belongs to.
        rects: () => this.takeStagedStr(x.ment_rects(sptr)),
        // The tagged sections' rects, canvas-relative JSON — the test
        // driver's second locator hook (ADR-0160): one {tag, ident, x, y,
        // w, h} entry per tagged section. Shipped alongside the rects like
        // the embeds.
        sections: () => this.takeStagedStr(x.ment_sections(sptr)),
        // The presented embeds' gesture table (ADR-0104): JSON
        // [{plane, w, h}] — the nested plane's protocol id and the window
        // frame's size, the client's pan arithmetic per embed. Shipped
        // alongside the rects like them.
        embeds: () => this.takeStagedStr(x.ment_embeds(sptr)),
        // The audio owner's refill request (ADR-0183): plan the stored
        // transport's window, mint voices, and drain the ordinary audio
        // batch through env.ment_host_audio. Returns the status JSON.
        refill: (req) => {
          const [p, l] = this.writeStr(JSON.stringify(req || {}));
          const n = x.ment_audio_refill(sptr, p, l);
          x.ment_free(p, l);
          return this.takeStagedStr(n);
        },
        // The owner-election state: the transport basis and the mix with no
        // plays, the same AudioBatch shape ment_host_audio posts.
        audioState: () => this.takeStagedStr(x.ment_audio_state(sptr)),
      };
    }

    // ---- the compositor (window side) --------------------------------------

    compositor() {
      const x = this.exports;
      const c = x.ment_compositor_new();
      const comp = {
        free: () => x.ment_compositor_free(c),
        apply: (msgsJson) => {
          const [p, l] = this.writeStr(msgsJson);
          const rc = x.ment_compositor_apply(c, p, l);
          x.ment_free(p, l);
          if (rc !== 0) throw new Error(this.readError() || 'compositor apply failed');
        },
        applyLog: (msgsJson) => {
          const [p, l] = this.writeStr(msgsJson);
          const rc = x.ment_compositor_apply_log(c, p, l);
          x.ment_free(p, l);
          if (rc !== 0) throw new Error(this.readError() || 'compositor apply_log failed');
        },
        warnings: () => {
          const n = x.ment_compositor_warnings(c);
          return this.takeStagedStr(n);
        },
        paintDelta: (w, h, scale) => {
          const len = x.ment_compositor_paint_delta(c, w, h, scale);
          return this.takeStaged(len);
        },
        sectionW: (id) => x.ment_compositor_section_w(c, id),
        sectionH: (id) => x.ment_compositor_section_h(c, id),
        sectionX: (id) => x.ment_compositor_section_x(c, id),
        sectionY: (id) => x.ment_compositor_section_y(c, id),
        // The section's root-space (canvas) position — the accumulated
        // ancestor chain, the hit-test space (ADR-0104): the resize ghost
        // classifies its press bands against the ring's root rect while
        // stretching in the parent's coordinate space.
        absX: (id) => x.ment_compositor_abs_x(c, id),
        absY: (id) => x.ment_compositor_abs_y(c, id),
        setModifiers: (mask) => x.ment_compositor_set_modifiers(c, mask),
        pointerDown: (x_, y_) => x.ment_compositor_pointer_down(c, x_, y_),
        pointerMove: (x_, y_) => x.ment_compositor_pointer_move(c, x_, y_),
        pointerUp: (x_, y_) => x.ment_compositor_pointer_up(c, x_, y_),
        scrollCommit: (x_, y_, ox, oy, fallback) => x.ment_compositor_scroll_commit(c, x_, y_, ox, oy, fallback),
        // The section a scroll commit at the point would route to (ADR-0104):
        // the client reads it to pick the pan arithmetic — the board plane
        // pans the screen, a nested plane pans its embed. 0 when nothing
        // captures at the point.
        scrollTarget: (x_, y_) => x.ment_compositor_scroll_target(c, x_, y_),
        paintPan: (id, ox, oy) => x.ment_compositor_paint_pan(c, id, ox, oy),
        // The standard morph-scroll wheel gesture (ADR-0279): is a section
        // armed, its authoritative offset and derived content extent, and
        // the provisional content translation delta paint-only.
        scrollSection: (id) => x.ment_compositor_scroll_section(c, id) === 1,
        scrollOffsetX: (id) => x.ment_compositor_scroll_ox(c, id),
        scrollOffsetY: (id) => x.ment_compositor_scroll_oy(c, id),
        scrollExtentW: (id) => x.ment_compositor_scroll_ew(c, id),
        scrollExtentH: (id) => x.ment_compositor_scroll_eh(c, id),
        scrollSnap: (id) => x.ment_compositor_scroll_snap(c, id),
        scrollThumbFrame: (id) => x.ment_compositor_scroll_thumb_frame(c, id),
        clearScrollThumb: (id) => x.ment_compositor_clear_scroll_thumb(c, id),
        paintScroll: (id, dx, dy) => x.ment_compositor_paint_scroll(c, id, dx, dy),
        paintOutline: (id, ox, oy) => x.ment_compositor_paint_outline(c, id, ox, oy),
        // The playhead phase (ADR-0183/0185): the browser's computed
        // song-frame position for the declared ephemeral phase. on = 0
        // restores the scene's static origin.
        playhead: (on, phase) => x.ment_compositor_playhead(c, on, phase),
        // The declared paint clock for the step and palette-cycle phases
        // (ADR-0225, ADR-0233, ADR-0234): the browser's current time in
        // milliseconds plus reduced-motion flag. Step latches per (section,
        // nonce), cycle per section; on = 0 restores the static posture.
        stepPhase: (on, nowMs, reduced) =>
          x.ment_compositor_step_phase(c, on, nowMs, reduced ? 1 : 0),
        // Whether any step-stamped (clamp or wrap) or cycle-stamped section
        // still needs frames (the browser rAF loop's gate).
        stepping: () => x.ment_compositor_stepping(c) !== 0,
        resizeFrame: (id) => x.ment_compositor_resize_frame(c, id),
        ringFrame: (id) => x.ment_compositor_ring_frame(c, id),
        barFrame: (id) => x.ment_compositor_bar_frame(c, id),
        barForRing: (id) => x.ment_compositor_bar_for_ring(c, id),
        setGestureRect: (id, rx, ry, rw, rh) => x.ment_compositor_set_gesture_rect(c, id, rx, ry, rw, rh),
        captures: (id, kind) => {
          const [p, l] = this.writeStr(kind);
          const hit = x.ment_compositor_captures(c, id, p, l);
          x.ment_free(p, l);
          return hit === 1;
        },
        gestureFrame: (id) => x.ment_compositor_gesture_frame(c, id),
        moveDragFrame: (id) => x.ment_compositor_move_drag_frame(c, id),
        // The tear-off classification (ADR-0141): the grabbed section
        // stamping the ui.section.drag prop — the tear drag's subject.
        // Asked before moveDragFrame: a cell press tears content out, it
        // does not move the morph.
        tearFrame: (id) => x.ment_compositor_tear_frame(c, id),
        // The slide classification (ADR-0176): the grabbed section
        // carrying the slider prop answers with its thumb section. The
        // compositor owns the gesture's arithmetic and ghost; the client
        // marks the drag active so the ghost holds until the commit's
        // batch, and repaints the compositor's frame.
        sliderFrame: (id) => x.ment_compositor_slider_frame(c, id),
        key: (text, modsMask) => {
          const [p, l] = this.writeStr(text);
          x.ment_compositor_key(c, p, l, modsMask);
          x.ment_free(p, l);
        },
        // Paste/text ingress (ADR-0249): the browser's paste listener hands
        // normalized plain text to the focused capturing section.
        text: (text) => {
          const [p, l] = this.writeStr(text);
          x.ment_compositor_text(c, p, l);
          x.ment_free(p, l);
        },
        takeEvents: () => {
          const n = x.ment_compositor_take_events(c);
          return this.takeStagedStr(n);
        },
      };
      return comp;
    }
  }

  global.MentaculusWasm = { load };
})(globalThis);
