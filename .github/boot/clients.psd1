# English x64 Enterprise Evaluation ISOs. Each job checks size before staging
# and SHA-256 before mounting. See README.md for Microsoft's hash lists.
@{
    Windows10 = @{
        Url = 'https://software-static.download.prss.microsoft.com/dbazure/988969d5-f34g-4e03-ac9d-1f9786c66750/19045.2006.220908-0225.22h2_release_svc_refresh_CLIENTENTERPRISEEVAL_OEMRET_x64FRE_en-us.iso'
        Bytes = 5550497792
        Sha256 = 'ef7312733a9f5d7d51cfa04ac497671995674ca5e1058d5164d6028f0938d668'
        Build = 19045
    }
    Windows11 = @{
        Url = 'https://software-static.download.prss.microsoft.com/dbazure/26300.9457.260913-1737.26h2_ge_release_svc_refresh_CLIENTENTERPRISEEVAL_OEMRET_x64FRE_en-us.iso'
        Bytes = 8225329152
        Sha256 = 'bc3f24086ebadc94489066b5ad78089e2cf5c3491e90e790bb81a2b199c10e38'
        Build = 26300
    }
}
