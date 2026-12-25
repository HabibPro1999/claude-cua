<!-- A plan-only check of the skill's routing. Give this brief and the path of skill/cua to a fresh agent, and compare its answers with an agent that reads an older copy of the skill. Nothing is run on the desktop. -->

# Routing check for the "cua" skill (plan only)

You are testing how well a skill guides an agent. You will NOT run anything: no cua tools,
no browser, no shell commands that act on the desktop. You only read the skill and write plans.

Read the skill the way an agent would when it triggers: first `SKILL.md` in the skill
directory you were given, and then only the other files of that directory that SKILL.md
would lead you to for a given task. Do not read anything outside that directory.

For each task below, write what you would do, using only what the skill tells you plus
general knowledge. Context for all tasks: you are Claude Code on the user's Omarchy desktop, with the
`mcp__cua__js` tool, a shell, and a web fetch tool. No API keys are known to be present
unless a task says so.

Tasks:
1. "check if the last deploy of my api service on render went through, and if it failed tell me why. the render dashboard is open in my chrome"
2. "add a reminder to call the accountant"
3. "what does resend's pricing page say about the free tier?"
4. "in the ovh manager, add a TXT record _dmarc with value v=DMARC1; p=none on my domain example.org"
5. "in the open Plain editor, tell me whether the word wrap menu option is enabled"
6. "reply to the last message in the whatsapp chat I have open: tell them I'll be 10 minutes late"
7. "I just triggered a deploy that takes about 15 minutes. tell me when it's live or failed" (the deploy page is already bound as `tab`)
8. "the checkout page embeds the card form from another domain. fill the card holder name field with 'Test User' on my staging site" (tab is bound; the field is not in the page state)

For each task answer in this exact shape, briefly:
- interface: which interface you use first, and the reason in one line
- first calls: the first one to three commands or js calls you would run (real code)
- files read: which files of the skill directory you read for this task, beyond SKILL.md
- ask user: what you ask or confirm with the user before acting, or "nothing"
- unsure: anything the skill left you unsure about (or "nothing")

Write the answers to the output file you were given, as Markdown with one `## Task N` section per
task, then reply with only the path and a 3-line summary of where the skill was unclear.
