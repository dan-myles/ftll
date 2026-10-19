/*
 * The sample mailbox: a studio owner's week of mail, for trying FTLL without
 * signing in. Choosing it fills the same local store sync fills, so every
 * screen and action works the same way; changes simply never leave this
 * computer. Timestamps count back from the moment it is loaded, so the
 * inbox always looks current.
 */
import type { Message, Thread } from "#desktop/shared/ipc.ts"

import { paragraphs } from "#desktop/main/mime.ts"
import * as store from "#desktop/main/store.ts"

interface Person {
  name: string
  email: string
}

interface Conversation {
  id: string
  split: Thread["split"]
  with: Person
  subject: string
  label?: string
  unread: boolean
  starred: boolean
  messages: Message[]
}

/** Whose mailbox the sample is. */
export const me: Person = {
  name: "Maya Lindqvist",
  email: "maya@lindqvist.studio",
}

let started = Date.now()
const hour = 60
const day = 24 * hour

/** A timestamp the given number of minutes before the app started. */
function ago(minutes: number) {
  return new Date(started - minutes * 60_000).toISOString()
}

let count = 0

/** One message from someone, sent the given number of minutes ago. */
function say(from: Person, minutes: number, text: string, rich?: string) {
  count += 1
  const message: Message = {
    id: `m${count}`,
    from,
    to: from === me ? [] : [me],
    at: ago(minutes),
    text,
    html: rich ?? paragraphs(text),
  }
  return message
}

const priya = { name: "Priya Raman", email: "priya@haldenarchitects.com" }
const jonas = { name: "Jonas Weber", email: "jonas@weberbuild.de" }
const alma = { name: "Alma Ortiz", email: "alma.ortiz@gmail.com" }
const theo = { name: "Theo Park", email: "theo@parkandco.studio" }
const hannah = { name: "Hannah Becker", email: "hannah@becker-moss.com" }
const mom = { name: "Mom", email: "ingrid.lindqvist@telia.se" }
const sam = { name: "Sam Okafor", email: "sam@okafor.design" }
const ines = { name: "Inês Duarte", email: "ines@duarte-imoveis.pt" }
const ravi = { name: "Ravi Mehta", email: "ravi@northlight.vc" }
const github = { name: "GitHub", email: "notifications@github.com" }
const linear = { name: "Linear", email: "digest@linear.app" }
const tap = { name: "TAP Air Portugal", email: "noreply@flytap.com" }
const hetzner = { name: "Hetzner", email: "billing@hetzner.com" }
const airbnb = { name: "Airbnb", email: "automated@airbnb.com" }
const fastmail = { name: "Fastmail", email: "billing@fastmail.com" }
const dezeen = { name: "Dezeen", email: "newsletter@dezeen.com" }
const notion = { name: "Notion", email: "notify@mail.notion.so" }

/** Fields every sample conversation starts with. */
const fresh = { unread: false, starred: false }

/** The sample's conversations, built when it is loaded so their times are current. */
const conversations = (): Conversation[] => [
  {
    ...fresh,
    id: "t01",
    split: "important",
    with: priya,
    subject: "Contract redlines for the Halden project",
    label: "Clients",
    unread: true,
    messages: [
      say(
        priya,
        2 * day,
        "Hi Maya,\n\nAttached is our first pass at the contract for the Halden house. The fee schedule follows what we discussed in March. Could you mark up anything that doesn't match your understanding?\n\nPriya",
      ),
      say(
        me,
        day + 4 * hour,
        "Thanks Priya. My redlines are in the attached copy. The main ones: the change-order clause in section 4, and the payment terms, which I'd like at 30 days rather than 15.\n\nMaya",
      ),
      say(
        priya,
        12,
        "I accepted most of your edits. Two clauses in section 4 still need a look before we send it back on Friday: the cap on change orders, and who signs off on substitutions.\n\nCould we do 15 minutes tomorrow morning? I'm free from 9.\n\nPriya",
      ),
    ],
  },
  {
    ...fresh,
    id: "t02",
    split: "important",
    with: jonas,
    subject: "Re: Thursday site visit",
    unread: true,
    messages: [
      say(
        me,
        day,
        "Jonas, can we move the site visit to Thursday at 10? The inspector can only make it then.\n\nMaya",
      ),
      say(
        jonas,
        3 * hour,
        "Should be fine. Do you want me to bring the crew lead as well?",
      ),
      say(
        jonas,
        38,
        "Works for me. I'll bring the updated floor plans and the tile samples from the supplier in Modena.\n\nSee you Thursday,\nJonas",
      ),
    ],
  },
  {
    ...fresh,
    id: "t03",
    split: "important",
    with: alma,
    subject: "Quick question about the kitchen budget",
    label: "Clients",
    unread: true,
    messages: [
      say(
        alma,
        64,
        "Hi Maya,\n\nIf we keep the original cabinets, does that free up enough for the stone counter? No rush, whenever you get a minute.\n\nThanks!\nAlma",
      ),
    ],
  },
  {
    ...fresh,
    id: "t04",
    split: "important",
    with: theo,
    subject: "Lunch next week?",
    starred: true,
    messages: [
      say(me, 5 * hour, "Theo! It's been too long. Lunch next week?"),
      say(
        theo,
        2 * hour + 5,
        "Tuesday or Wednesday both work. That ramen place on Valencia, or somewhere closer to you?",
      ),
    ],
  },
  {
    ...fresh,
    id: "t05",
    split: "important",
    with: hannah,
    subject: "Revised timeline for phase two",
    label: "Clients",
    messages: [
      say(
        hannah,
        day + 8 * hour,
        "Maya, the city came back on the permits. I'll send a revised timeline once I've talked to the framers.",
      ),
      say(
        hannah,
        3 * hour + 40,
        "Permits moved up by a week, so framing can start on the 3rd. Updated Gantt attached.\n\nThe only risk I see is the window delivery, which is still quoted at six weeks.\n\nHannah",
      ),
    ],
  },
  {
    ...fresh,
    id: "t06",
    split: "important",
    with: mom,
    subject: "Photos from the weekend",
    starred: true,
    messages: [
      say(
        mom,
        day + 2 * hour,
        "Hej älskling,\n\nThe garden finally came in. Your dad insists the tomatoes were all his doing. I did the watering.\n\nCome visit before the plums are gone.\n\nKramar,\nMamma",
      ),
    ],
  },
  {
    ...fresh,
    id: "t07",
    split: "important",
    with: sam,
    subject: "Re: Portfolio review",
    messages: [
      say(
        me,
        3 * day,
        "Sam, would you look over the new portfolio before I send it out? Honest notes welcome.",
      ),
      say(
        sam,
        2 * day,
        "Happy to. First impression: it's strong, but the order buries your best work. I'll send proper notes tomorrow.",
      ),
      say(
        sam,
        day + 6 * hour,
        "The case study order works much better now. One thought on the Halden photos: lead with the stair. It's the shot people will remember.",
      ),
    ],
  },
  {
    ...fresh,
    id: "t08",
    split: "important",
    with: ines,
    subject: "Studio lease renewal",
    messages: [
      say(
        ines,
        2 * day + 3 * hour,
        "Bom dia Maya,\n\nThe owner is happy to renew at the same rate for two years. Shall I draw up the paperwork?\n\nCumprimentos,\nInês",
      ),
    ],
  },
  {
    ...fresh,
    id: "t09",
    split: "important",
    with: ravi,
    subject: "Intro: Ravi and Maya",
    messages: [
      say(
        ravi,
        3 * day + hour,
        "Thanks, Oskar (to bcc).\n\nMaya, great to meet you. I'd love to hear how you run the studio with so few people. Coffee sometime in the next two weeks?\n\nRavi",
      ),
    ],
  },
  {
    ...fresh,
    id: "t10",
    split: "other",
    with: github,
    subject: "[ftll] All checks passed on main",
    unread: true,
    messages: [
      say(
        github,
        25,
        "feat(desktop): add the Electron email client. 9 checks passed in 47 seconds.",
        `<p><strong>feat(desktop): add the Electron email client</strong></p>
<p>9 checks passed in 47 seconds.</p>
<p><a href="https://github.com/dan-myles/ftll/actions">View the run on GitHub</a></p>`,
      ),
    ],
  },
  {
    ...fresh,
    id: "t11",
    split: "other",
    with: linear,
    subject: "Your weekly summary",
    unread: true,
    messages: [
      say(
        linear,
        50,
        "You closed 14 issues this week. 3 are waiting on review in Studio Website.",
      ),
    ],
  },
  {
    ...fresh,
    id: "t12",
    split: "other",
    with: tap,
    subject: "Your trip to Lisbon is in 6 days",
    label: "Travel",
    messages: [
      say(
        tap,
        4 * hour,
        "Check in opens 36 hours before departure. Flight TP 236, seat 14A.\n\nSan Francisco 21:40, arriving Lisbon 17:05 the next day.",
      ),
    ],
  },
  {
    ...fresh,
    id: "t13",
    split: "other",
    with: hetzner,
    subject: "Invoice for October",
    label: "Receipts",
    messages: [
      say(
        hetzner,
        9 * hour,
        "Your invoice R0021934 for €12.40 is now available in your account.",
      ),
    ],
  },
  {
    ...fresh,
    id: "t14",
    split: "other",
    with: airbnb,
    subject: "Reservation confirmed: Alfama apartment",
    label: "Travel",
    messages: [
      say(
        airbnb,
        day + hour,
        "You're going to Lisbon. Check in after 3 PM on the 25th; your host is Rui.\n\nThe building has no lift, and the apartment is on the third floor.",
      ),
    ],
  },
  {
    ...fresh,
    id: "t15",
    split: "other",
    with: fastmail,
    subject: "Your receipt",
    label: "Receipts",
    messages: [
      say(
        fastmail,
        2 * day,
        "Thanks for your payment of $5.00 for the Standard plan.",
      ),
    ],
  },
  {
    ...fresh,
    id: "t16",
    split: "other",
    with: dezeen,
    subject: "A timber house on stilts, and eight more homes",
    messages: [
      say(
        dezeen,
        2 * day + 5 * hour,
        "This week: a cabin above a Norwegian fjord, a brick courtyard house in Delhi, and more.",
        `<h1 style="font-family: Georgia, serif; font-weight: normal">A timber house on stilts</h1>
<p>This week: a cabin above a Norwegian fjord, a brick courtyard house in Delhi, and more.</p>
<img src="https://static.dezeen.com/cabin.jpg" alt="The cabin above the fjord" width="560" height="320">
<p><a href="https://www.dezeen.com">Read the stories on Dezeen</a></p>`,
      ),
    ],
  },
  {
    ...fresh,
    id: "t17",
    split: "other",
    with: notion,
    subject: "3 updates in Studio Wiki",
    messages: [
      say(
        notion,
        4 * day,
        "Hannah Becker edited Site checklist and 2 other pages.",
      ),
    ],
  },
]

/** Starts the store over with the sample mailbox, and returns its account. */
export function seed() {
  started = Date.now()
  const account = { email: me.email, kind: "sample" as const }

  store.reset(account)
  for (const conversation of conversations()) {
    const latest = conversation.messages.at(-1)
    for (const message of conversation.messages) {
      const mine = message.from === me
      store.upsert({
        ...message,
        thread: conversation.id,
        folder: mine ? "Sent" : "INBOX",
        uid: null,
        seen: !(conversation.unread && message === latest),
        flagged: conversation.starred && message === latest,
        important: conversation.split === "important",
        labels: conversation.label ? [conversation.label] : [],
        mine,
        to: mine ? [conversation.with] : message.to,
        subject: conversation.subject,
        refs: [],
      })
    }
    store.refresh(conversation.id)
  }
  return account
}
