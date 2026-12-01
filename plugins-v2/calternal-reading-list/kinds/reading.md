---
kind: reading
name: Reading
format: 1
folder: Reading
editable: outside
fields:
  title: text, required
  url: url, required
  read: yes/no, default no
  added: date, default today
  site: = domain(url)
row: title title, subtitle site
search: title, site, body
operations:
  add: url, title
  mark read: set read = yes, when not read, swipe, primary
    label: "Mark read"
---
Links saved to read later. One file per link.
