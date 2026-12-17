// Validates a docx, xlsx or pptx with the Open XML SDK. Prints each error's description and
// path; exits 0 when there are none, 1 otherwise (including when the file cannot be opened).
using DocumentFormat.OpenXml.Packaging;
using DocumentFormat.OpenXml.Validation;

if (args.Length != 1)
{
    Console.Error.WriteLine("usage: check_ooxml <file.docx|xlsx|pptx>");
    return 2;
}

var path = args[0];
try
{
    using OpenXmlPackage package = Path.GetExtension(path).ToLowerInvariant() switch
    {
        ".docx" => WordprocessingDocument.Open(path, false),
        ".xlsx" => SpreadsheetDocument.Open(path, false),
        ".pptx" => PresentationDocument.Open(path, false),
        _ => throw new InvalidOperationException("not a docx, xlsx or pptx name"),
    };
    var errors = new OpenXmlValidator().Validate(package).ToList();
    foreach (var e in errors)
    {
        Console.WriteLine($"{e.Description} [{e.Path?.XPath ?? "?"}]");
    }
    return errors.Count == 0 ? 0 : 1;
}
catch (Exception e)
{
    Console.WriteLine($"cannot open: {e.Message}");
    return 1;
}
