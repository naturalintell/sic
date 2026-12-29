# Peer review, citation networks, paper mills

Usual problems: papers made to order, bought citations, reviewers who are the authors, citations to work that does not exist or was retracted.

1. **Text traces.** `sic fetch` once, then `sic scan papers/ --only text,refs,record`
   Tortured phrases ("counterfeit consciousness"), leftover chatbot text, generator output (SCIgen, Mathgen), copied passages, retracted references.
   One tortured phrase is weak evidence. Several, or one next to other traces, is not.
2. **References.** `sic refs paper.pdf --online`. References that do not exist point to generated text; then check whether the cited works support the sentences that cite them.
3. **Compare a batch.** `sic compare a.pdf b.pdf c.pdf` finds shared text, tables and images across papers from different groups, the signature of a template.
4. **Citation network.** Export edges `[from, to, count]` for journals or authors, from OpenAlex or Crossref, for a whole field (100 nodes or more), then `graph.citation_cartel`.
   Read the citing sentences in the flagged group: blocks of references with no bearing on the text are the sign.
5. **Review records.** `graph.review_ring` with reviewer, authors, score, whether the author suggested the reviewer, the e-mail address and the days taken.
   Confirm identities through the institution's page, never through the address that was supplied.
6. **Hidden instructions to AI reviewers.** `text.hidden_prompt`, `text.hidden_text`. Some conferences plant hidden text themselves to catch AI-written reviews: ask before accusing.
7. **What not to use.** Country, institution, name and quality of English are not evidence. This tool does not score them and neither should you.
