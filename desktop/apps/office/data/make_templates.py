#!/usr/bin/env python3
"""Writes the templates Office's Home offers under "From a template".

Run from anywhere: `python3 desktop/apps/office/data/make_templates.py`.
Each file is Plutos's own container (a zip holding body.json) in the document,
spreadsheet or slide format, so Docs, Sheets and Slides open it like any file
they made. The Rust test `templates_load_and_validate` (apps/office/tests)
reads every file back through the real loader and validator.
"""
import json
import pathlib
import zipfile

OUT = pathlib.Path(__file__).resolve().parent / "templates"
OUT.mkdir(exist_ok=True)

RUST = {"r": 0x8E, "g": 0x3B, "b": 0x22}  # --rust, 7.0:1 on a white page


def write(name, body):
    path = OUT / name
    # A fixed timestamp keeps the file the same each run.
    info = zipfile.ZipInfo("body.json", date_time=(2026, 12, 13, 0, 0, 0))
    info.compress_type = zipfile.ZIP_DEFLATED
    info.external_attr = 0o644 << 16
    with zipfile.ZipFile(path, "w") as z:
        z.writestr(info, json.dumps(body, ensure_ascii=False, separators=(",", ":")))
    print("wrote", path.name)


# ---------------------------------------------------------------- documents

def run(text, **kw):
    return {"text": text, **kw}


def h(level, text):
    return {"type": "heading", "level": level, "runs": [run(text, color=RUST) if level == 1 else run(text)]}


def p(*runs, align="Left"):
    return {"type": "paragraph", "align": align, "runs": [r if isinstance(r, dict) else run(r) for r in runs]}


def hint(text):
    """Guidance in italics: the writer replaces it."""
    return p(run(text, italic=True))


def ol(*items):
    return {"type": "list", "ordered": True, "items": [[run(i)] for i in items]}


def ul(*items):
    return {"type": "list", "ordered": False, "items": [[run(i)] for i in items]}


def table(header, *rows):
    cells = [[[run(c, bold=True)] for c in header]]
    cells += [[[run(c)] for c in r] for r in rows]
    return {"type": "table", "header_rows": 1, "rows": cells}


def doc(title, blocks):
    return {"format_version": 1, "title": title, "page": "A4", "blocks": blocks}


lab = doc("Lab report", [
    h(1, "Lab report: title of the experiment"),
    p(run("Name: ", bold=True), "your name   ", run("Class: ", bold=True), "class and section   ",
      run("Date: ", bold=True), "date of the experiment"),
    p(run("Lab partner: ", bold=True), "name (if you worked together)   ", run("Teacher: ", bold=True), "teacher's name"),
    h(2, "Aim"),
    hint("One sentence: what are you trying to find out or show?"),
    h(2, "Apparatus and materials"),
    ul("List everything you used", "Give sizes or ranges where they matter"),
    h(2, "Theory"),
    hint("The idea behind the experiment, and the formula you will use. Say what each symbol means."),
    h(2, "Method"),
    ol("Set up the apparatus as shown in your diagram.", "Say what you changed, and what you measured.",
       "Say how many times you repeated it."),
    hint("Add a labelled diagram here. Use Insert, then Picture."),
    h(2, "Observations"),
    table(["Trial", "What you changed", "What you measured", "Units"],
          ["1", "", "", ""], ["2", "", "", ""], ["3", "", "", ""], ["Mean", "", "", ""]),
    h(2, "Calculations"),
    hint("Show one full worked example, then say the rest were done the same way."),
    h(2, "Results"),
    hint("Your final answer, with its units, and how sure you are of it (the spread of your trials)."),
    h(2, "Discussion"),
    ul("Does the result match what the theory says? If not, by how much?",
       "What could have caused errors, and which mattered most?",
       "What would you change to make it better?"),
    h(2, "Conclusion"),
    hint("Answer the aim in one or two sentences."),
    h(2, "References"),
    hint("Your textbook, notes or website, with the page or the address."),
])

essay = doc("Essay", [
    h(1, "Essay title"),
    p(run("Name: ", bold=True), "your name   ", run("Subject: ", bold=True), "subject   ",
      run("Teacher: ", bold=True), "teacher's name   ", run("Date: ", bold=True), "date"),
    h(2, "Introduction"),
    hint("Start with something that makes the reader want to know more. Give a little background. "
         "End with your thesis: the one sentence your whole essay argues."),
    h(2, "First argument"),
    hint("Point: say what this paragraph is about. Evidence: a fact, a quotation or an example. "
         "Explain: why it proves your point. Link: how it leads to your thesis."),
    h(2, "Second argument"),
    hint("Point, evidence, explain, link."),
    h(2, "Third argument"),
    hint("Point, evidence, explain, link. Put your strongest argument first or last."),
    h(2, "The other side"),
    hint("What would someone who disagrees say? Answer them fairly, then say why you still think you are right."),
    h(2, "Conclusion"),
    hint("Say your thesis again in new words. Sum up your arguments in a line each. "
         "End with what it means, not with new evidence."),
    h(2, "References"),
    hint("Every book, article or site you used, in the style your teacher asks for."),
])

write("lab-report.pikkodoc", lab)
write("essay.pikkodoc", essay)


# -------------------------------------------------------------- spreadsheets

def cell(row, col, text, fmt="General", bold=False):
    return {"row": row, "col": col, "input": text, "fmt": fmt, "bold": bold}


def sheet(name, widths, cells, charts=()):
    return {"name": name, "col_widths": widths, "cells": cells, "charts": list(charts)}


def book(title, sheets):
    return {"format_version": 1, "title": title, "sheets": sheets}


# Revision timetable
days = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
slots = ["6:00 - 7:00", "7:00 - 8:00", "16:00 - 17:00", "17:00 - 18:00", "18:00 - 19:00", "19:00 - 20:00",
         "20:00 - 21:00", "21:00 - 22:00"]
plan = {  # (slot, day) -> subject: a start that is meant to be replaced
    (0, 0): "Maths", (0, 2): "Maths", (0, 4): "Maths", (2, 0): "Physics", (2, 1): "Chemistry", (2, 2): "Physics",
    (2, 3): "Chemistry", (2, 4): "English", (3, 0): "Physics", (3, 1): "Chemistry", (3, 3): "Biology",
    (4, 1): "Maths", (4, 3): "Maths", (5, 5): "Past papers", (6, 5): "Past papers", (3, 6): "Rest", (4, 6): "Rest",
}
tt = [cell(0, 0, "Revision timetable", bold=True),
      cell(1, 0, "Week starting"), cell(1, 1, "type the date")]
tt += [cell(3, 0, "Time", bold=True)] + [cell(3, 1 + i, d, bold=True) for i, d in enumerate(days)]
for r, s in enumerate(slots):
    tt.append(cell(4 + r, 0, s))
for (r, c), v in plan.items():
    tt.append(cell(4 + r, 1 + c, v))
last = 4 + len(slots) - 1  # 0-based last slot row
tt.append(cell(last + 2, 0, "Study blocks", bold=True))
for i in range(7):
    col = "BCDEFGH"[i]
    tt.append(cell(last + 2, 1 + i, f'=COUNTA({col}5:{col}{last + 1})'))
tt.append(cell(last + 3, 0, "Total this week", bold=True))
tt.append(cell(last + 3, 1, f"=SUM(B{last + 3}:H{last + 3})", bold=True))
tt.append(cell(last + 5, 0, "Tip: a block is one hour. Keep Sunday evening light, and put your hardest subject in your best hour."))

subjects = [cell(0, 0, "Subject", bold=True), cell(0, 1, "Exam date", bold=True),
            cell(0, 2, "Hours planned", bold=True), cell(0, 3, "Hours done", bold=True),
            cell(0, 4, "Done", bold=True)]
for i, (sub, planned) in enumerate([("Maths", 20), ("Physics", 16), ("Chemistry", 16), ("Biology", 12), ("English", 8)]):
    r = 1 + i
    subjects += [cell(r, 0, sub), cell(r, 1, "type the date"), cell(r, 2, str(planned)), cell(r, 3, "0"),
                 cell(r, 4, f"=IF(C{r + 1}=0,0,D{r + 1}/C{r + 1})", "Percent")]
subjects += [cell(7, 0, "All subjects", bold=True), cell(7, 2, "=SUM(C2:C6)", bold=True),
             cell(7, 3, "=SUM(D2:D6)", bold=True), cell(7, 4, "=IF(C8=0,0,D8/C8)", "Percent", True)]

write("revision-timetable.pikkosheet", book("Revision timetable", [
    sheet("Week", [110, 90, 90, 90, 90, 90, 90, 90], tt),
    sheet("Subjects", [140, 110, 110, 110, 80], subjects,
          [{"kind": "Bar", "title": "Hours done by subject",
            "series": [{"name": "Hours done", "values": "D2:D6", "labels": "A2:A6"}], "anchor": [9, 0]}]),
]))

# Budget
bud = [cell(0, 0, "Monthly budget", bold=True), cell(1, 0, "Month"), cell(1, 1, "type the month"),
       cell(3, 0, "Money in", bold=True), cell(3, 1, "Planned", bold=True), cell(3, 2, "Actual", bold=True),
       cell(3, 3, "Difference", bold=True)]
income = [("Pocket money", 3000), ("Part-time work", 2000), ("Scholarship", 0)]
for i, (n, v) in enumerate(income):
    r = 4 + i
    bud += [cell(r, 0, n), cell(r, 1, str(v), "Rupee"), cell(r, 2, str(v), "Rupee"),
            cell(r, 3, f"=C{r + 1}-B{r + 1}", "Rupee")]
bud += [cell(7, 0, "Total in", bold=True), cell(7, 1, "=SUM(B5:B7)", "Rupee", True),
        cell(7, 2, "=SUM(C5:C7)", "Rupee", True), cell(7, 3, "=C8-B8", "Rupee", True)]
bud += [cell(9, 0, "Money out", bold=True), cell(9, 1, "Planned", bold=True), cell(9, 2, "Actual", bold=True),
        cell(9, 3, "Difference", bold=True)]
spend = [("Food and snacks", 1500), ("Travel", 600), ("Books and printing", 500), ("Phone and data", 300),
         ("Fun and friends", 600), ("Savings", 1000)]
for i, (n, v) in enumerate(spend):
    r = 10 + i
    bud += [cell(r, 0, n), cell(r, 1, str(v), "Rupee"), cell(r, 2, "0", "Rupee"),
            cell(r, 3, f"=B{r + 1}-C{r + 1}", "Rupee")]
bud += [cell(16, 0, "Total out", bold=True), cell(16, 1, "=SUM(B11:B16)", "Rupee", True),
        cell(16, 2, "=SUM(C11:C16)", "Rupee", True), cell(16, 3, "=B17-C17", "Rupee", True)]
bud += [cell(18, 0, "Left over", bold=True), cell(18, 1, "=B8-B17", "Rupee", True),
        cell(18, 2, "=C8-C17", "Rupee", True),
        cell(19, 0, "Over budget?"), cell(19, 2, '=IF(C19<0,"Yes: spend less","No")')]
bud += [cell(21, 0, "Tip: fill Actual as you spend. A positive Difference under Money out means you spent less than planned.")]
write("budget.pikkosheet", book("Budget", [
    sheet("Budget", [190, 110, 110, 110], bud,
          [{"kind": "Pie", "title": "Where the money goes",
            "series": [{"name": "Planned", "values": "B11:B16", "labels": "A11:A16"}], "anchor": [3, 5]}]),
]))


# -------------------------------------------------------------------- slides

def runs(t):
    return [run(t)]


def slide(layout, title, body=(), right=(), notes=""):
    return {"layout": layout, "title": runs(title), "body": [runs(b) for b in body],
            "right": [runs(r) for r in right], "image": None, "notes": notes}


deck = {"format_version": 1, "title": "Class presentation", "theme": "Pikko", "slides": [
    slide("Title", "Title of your talk", ["Your name, class and date"],
          notes="Say hello, say your name, and say what you will talk about in one sentence."),
    slide("TitleBody", "What we will cover",
          ["The question we asked", "What we found out", "Why it matters", "What to remember"],
          notes="Keep this slide short. Four points at most, so people know where you are going."),
    slide("Section", "The question", ["What did we want to know?"]),
    slide("TitleBody", "Why it matters",
          ["Who is affected, and how", "One fact or number that makes people care", "What happens if we ignore it"],
          notes="One idea per line. If you can say it in five words, do."),
    slide("TwoColumn", "Before and after",
          ["Before", "What things were like", "Add a number or an example"],
          ["After", "What changed", "Add a number or an example"],
          notes="Put two things side by side that you want people to compare."),
    slide("Section", "What we found", ["The evidence"]),
    slide("TitleBody", "Our results",
          ["Finding one, with a number", "Finding two, with a number", "The surprise, if there was one"],
          notes="Say each number out loud and say what it means. Do not just read the slide."),
    slide("TitleBody", "Summary",
          ["The question, in one line", "The answer, in one line", "What to do next"],
          notes="If people remember only this slide, it should be enough."),
    slide("Title", "Thank you", ["Any questions?"],
          notes="Smile, stop talking, and wait. Count to five before you answer the first question."),
]}
write("class-presentation.pikkoslides", deck)
