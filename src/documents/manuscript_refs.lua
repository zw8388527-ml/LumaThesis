-- LumaThesis manuscript links for Pandoc 3. The first pass converts only
-- diagram and table citations. This keeps citeproc from resolving them as
-- publications. Each output writer then indexes the localized document.
local types = {
  Figure = {key = "fig", meta = "figure-title", macro = "figurename"},
  Table  = {key = "tbl", meta = "table-title",  macro = "tablename"}
}
local marker = "lumathesis-xref"

local function check(ok, message)
  if not ok then error("LumaThesis cross-reference: " .. message, 0) end
  return ok
end

local function labels(metadata)
  local result = {}
  for name, spec in pairs(types) do
    local value = metadata[spec.meta]
    local text = value and pandoc.utils.stringify(value) or name
    check(text:find("%S"), "blank " .. spec.meta)
    result[name] = text
  end
  return result
end

local function index(doc, names)
  local symbols, nextNumber, serial = {}, {Figure = 1, Table = 1}, 0
  local function add(block)
    local name, id = block.tag, block.identifier
    local prefix = types[name].key
    check(id:match("^" .. prefix .. ":[%w._-]+$"),
          name .. " needs an identifier like #" .. prefix .. ":sample (found '" .. id .. "')")
    check(not symbols[id], "duplicate identifier " .. id)
    local legend = block.caption.long[1]
    check(legend and (legend.tag == "Plain" or legend.tag == "Para") and #legend.content > 0,
          "expected caption text for " .. id)

    local explicit = block.attributes["ref-label"]
    local skip = block.classes:includes("unnumbered")
    if name == "Figure" and #block.content == 1 then
      local inside = block.content[1].content
      if inside and #inside == 1 and inside[1].tag == "Image" then
        skip = skip or inside[1].classes:includes("unnumbered")
        explicit = explicit or inside[1].attributes["ref-label"]
      end
    end
    serial = serial + 1
    local row = {
      title = names[name], kind = name, label = explicit,
      bookmark = ("lt_%s_%08d"):format(prefix, serial), slot = 2000000 + serial
    }
    if not skip then
      row.number = nextNumber[name]
      row.label = row.title .. " " .. row.number
      nextNumber[name] = row.number + 1
    end
    symbols[id] = row
  end
  doc:walk({traverse = "topdown", Figure = add, Table = add})
  return function(id, linked)
    local row = check(symbols[id], "missing destination " .. tostring(id))
    if linked then
      check(row.label and row.label:find("%S"), "set ref-label for unnumbered destination " .. id)
    end
    return row
  end
end

local function bind(find)
  return function(group)
    local refs, bibliography = pandoc.Inlines{}, false
    for _, part in ipairs(group.citations) do
      local key = part.id
      if key:sub(1, 4) == "fig:" or key:sub(1, 4) == "tbl:" then
        local info = find(key, true)
        if #refs ~= 0 then refs:extend({pandoc.Str(";"), pandoc.Space()}) end
        refs:extend(part.prefix)
        if #part.prefix ~= 0 then refs:insert(pandoc.Space()) end
        local attrs = pandoc.Attr("", {marker}, {target = key})
        refs:insert(pandoc.Span({pandoc.Str(info.label)}, attrs))
        refs:extend(part.suffix)
      else
        bibliography = true
      end
    end
    if #refs == 0 then return nil end
    check(not bibliography, "use separate groups for citations and cross-references")
    return refs
  end
end

-- Only generated bookmark names, integer values and built-in field codes
-- enter markup. Escape the displayed value independently.
local escapes = {["&"]="&amp;", ["<"]="&lt;", [">"]="&gt;"}
local function run(text)
  local literal = tostring(text):gsub("[&<>]", escapes)
  return ("<w:r><w:t>%s</w:t></w:r>"):format(literal)
end
local function word_link(_, row)
  local link = ('<w:hyperlink w:anchor="%s">%s</w:hyperlink>'):format(
      row.bookmark, run(row.number or row.label))
  if not row.number then return pandoc.RawInline("openxml", link) end
  local field = ('<w:fldSimple w:instr=" REF %s \\h ">%s</w:fldSimple>'):format(row.bookmark, link)
  return {pandoc.Str(row.title .. utf8.char(160)), pandoc.RawInline("openxml", field)}
end
local function word_caption(block, row)
  local range = '<w:bookmarkStart w:id="%d" w:name="%s"/>%s<w:bookmarkEnd w:id="%d"/>'
  local counter = ""
  local heading = pandoc.Inlines{}
  if row.number then
    counter = ('<w:fldSimple w:instr=" SEQ %s \\* ARABIC ">%s</w:fldSimple>'):format(
        row.kind, run(row.number))
    heading:extend({pandoc.Str(row.title), pandoc.Space()})
  end
  heading:insert(pandoc.RawInline("openxml", range:format(row.slot, row.bookmark, counter, row.slot)))
  if row.number then heading:extend({pandoc.Str("."), pandoc.Space()}) end
  local first = block.caption.long[1]
  heading:extend(first.content)
  first.content = heading
  block.caption.long[1] = first
  return block
end

local function tex_literal(text)
  return pandoc.write(pandoc.Pandoc({pandoc.Plain({pandoc.Str(text)})}), "latex")
end
local function tex_link(key, row)
  if row.number then
    return pandoc.RawInline("latex", ("%s~\\ref{%s}"):format(tex_literal(row.title), key))
  end
  return pandoc.RawInline("latex", ("\\hyperlink{%s}{%s}"):format(key, tex_literal(row.label)))
end
local function tex_caption(block, row)
  if row.number then return nil end
  check(row.kind == "Figure", "unnumbered tables are unavailable in TeX")
  local out = pandoc.Blocks{}
  local function line(text) out:insert(pandoc.RawBlock("latex", text)) end
  line("\\begin{figure}")
  line("\\centering")
  line(("\\hypertarget{%s}{}\\par"):format(block.identifier))
  out:extend(block.content)
  line("\\caption*{" .. pandoc.write(pandoc.Pandoc(block.caption.long), "latex") .. "}")
  line("\\end{figure}")
  return out
end
local function tex_preamble(meta, names)
  local key = "header-includes"
  local content = meta[key]
  local list = pandoc.MetaList{}
  if content then
    if pandoc.utils.type(content) == "List" then list:extend(content) else list:insert(content) end
  end
  local commands = {"\\usepackage{caption}"}
  for _, name in ipairs({"Figure", "Table"}) do
    local cmd = "\\AtBeginDocument{\\renewcommand{\\%s}{%s}}"
    table.insert(commands, cmd:format(types[name].macro, tex_literal(names[name])))
  end
  list:insert(pandoc.MetaBlocks({pandoc.RawBlock("latex", table.concat(commands, "\n"))}))
  meta[key] = list
end

function Pandoc(doc)
  local titles = labels(doc.meta)
  local find = index(doc, titles)
  if FORMAT == "json" then return doc:walk({Cite = bind(find)}) end
  local link, caption
  if FORMAT == "docx" then
    link, caption = word_link, word_caption
  elseif FORMAT == "latex" then
    tex_preamble(doc.meta, titles)
    link, caption = tex_link, tex_caption
  else
    return doc
  end
  local function resolve(span)
    if span.classes:includes(marker) or span.classes:includes("ps-xref") then
      local key = span.attributes.target
      return link(key, find(key, true))
    end
  end
  local function render(block) return caption(block, find(block.identifier)) end
  return doc:walk({Span = resolve}):walk({Figure = render, Table = render})
end
