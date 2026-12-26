// The conversation in the Assistant panel: each question, and its answer as it is written.
// It only draws; assistant.html decides what is asked and stopped.
'use strict';

const CHAT_KEEP = 60; // questions kept on screen

function createChat(list, { openLink, copy, changed }) {
  const scroller = list.parentElement;
  const el = (tag, className, text = '') => {
    const e = document.createElement(tag);
    e.className = className;
    e.textContent = text;
    return e;
  };
  const button = (text, onClick) => {
    const b = el('button', 'chat-action', text);
    b.type = 'button';
    b.addEventListener('click', () => onClick(b));
    return b;
  };
  // Follow the answer, unless the person scrolled up to read.
  const keepInView = change => {
    const atEnd = scroller.scrollHeight - scroller.clientHeight - scroller.scrollTop < 40;
    change();
    if (atEnd) scroller.scrollTop = scroller.scrollHeight;
  };
  const add = row => {
    list.append(row);
    while (list.childElementCount > CHAT_KEEP) list.firstElementChild.remove();
    scroller.scrollTop = scroller.scrollHeight;
    changed();
  };
  const actionsFor = text => {
    const row = el('div', 'chat-actions');
    row.append(button('Copy', async b => {
      b.textContent = await copy(text) ? 'Copied' : 'Couldn’t copy';
      setTimeout(() => { b.textContent = 'Copy'; }, 1500);
    }));
    return row;
  };

  /** A question, and the answer that fills in under it. */
  function ask(question) {
    const row = el('article', 'chat-turn');
    const status = el('div', 'chat-status', 'Thinking…');
    status.setAttribute('role', 'status');
    const answer = el('div', 'chat-answer');
    answer.setAttribute('aria-busy', 'true');
    row.append(el('div', 'chat-question', question), answer, status);
    add(row);

    let text = '';
    let frame = 0;
    const draw = (over = false) => {
      frame = 0;
      keepInView(() => answer.replaceChildren(renderMarkdown(over ? text : closeOpenBold(text), openLink)));
    };
    const end = () => {
      cancelAnimationFrame(frame);
      draw(true);
      status.remove();
      answer.removeAttribute('aria-busy');
    };
    return {
      write(more) {
        text += more;
        status.hidden = true;
        // shortcut: the whole answer is drawn again at each frame; draw only its last block if long ones lag.
        frame ||= requestAnimationFrame(() => draw());
      },
      done(whole) {
        text = whole;
        keepInView(() => { end(); row.append(actionsFor(whole)); });
      },
      /** Ended without an answer: what was written stays, with why and, for an error, Try again
       * (`retry` says whether it asked again). */
      stopped(why, retry) {
        keepInView(() => {
          end();
          const note = el('div', retry ? 'chat-note bad' : 'chat-note', why);
          if (retry) {
            note.setAttribute('role', 'alert');
            note.append(button('Try again', () => { if (retry()) { row.remove(); changed(); } }));
          }
          row.append(note);
        });
      }
    };
  }

  return {
    ask,
    /** Something Caprec said outside a question (Live's last reply). */
    say(text) {
      const row = el('article', 'chat-turn');
      const answer = el('div', 'chat-answer');
      answer.append(renderMarkdown(text, openLink));
      row.append(answer, actionsFor(text));
      add(row);
    },
    clear() {
      list.replaceChildren();
      changed();
    },
    get empty() { return !list.childElementCount; }
  };
}
