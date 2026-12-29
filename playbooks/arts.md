# Art history, archaeology, history, literature

Usual problems: materials that did not exist at the claimed date, invented ownership histories, altered or invented quotations, forged documents, sources that do not exist.

1. **Scan the text and the images.** `sic scan article.pdf images/`
2. **Technical analysis.** List every material the report found:
   ```json
   {"check":"arts.anachronism","input":{"label":"Portrait of a man","claimed_year":1650,"found":["titanium white","lead white","polyester canvas"]}}
   ```
   First-use dates are conservative and built in. A hit needs one more question: original layer, or later restoration?
3. **Ownership history.** `arts.provenance` with each owner's life dates and years of ownership, and the youngest tree ring if the panel was dated.
   Then look for gaps, above all 1933-1945, and check that each named sale and dealer existed.
4. **Quotations.** Get the source and run `text.quote` with `source_file`. It finds dropped negations, changed words and unmarked cuts.
   Look the page number up as well.
5. **Sources.** `sic refs article.pdf --online` checks DOIs and titles. Archives and old books are rarely in Crossref, so check shelf marks with the archive's own finding aid.
   A source that nobody else has ever cited deserves a direct request to the holder.
6. **Text reuse.** `sic compare article.pdf earlier_work.pdf` finds long shared passages. Translation and close paraphrase need reading.
7. **Read as an expert would.** Spelling, titles, currencies, place names and calendars of the period; letter forms and paper of documents; whether the find spot fits the object.
