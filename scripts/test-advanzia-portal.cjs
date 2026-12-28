// Offline WebKit-script contract tests. No bank, browser profile or credentials are used.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');
const source = fs.readFileSync('GiroCrabApp/Sources/GiroCrabUI/AdvanziaScripts.swift','utf8');
const hook = source.match(/static let hook = #"""\n([\s\S]*?)\n    """#/)[1];
const id = '00000000-0000-4000-8000-000000000001';
const base = '/api/accounts/' + id;
function environment({origin='https://mein.advanzia.com',status=200,balance=-12.34,accountId=id,currency='EUR',creditLimit=5000,openToBuy=3201.07,statementResponse,script=hook}={}) {
    const calls = [];
    const context = {location:{origin,href:origin+'/'}, URL,Request,Response,TextDecoder,AbortController,btoa,setTimeout,clearTimeout,
        performance:{getEntriesByType:()=>[{name:'https://mein.advanzia.com'+base+'/transactions'}]},
        XMLHttpRequest:class {open() {}},
        fetch:async (url,options)=>{
            calls.push([url,options]);
            if (url.startsWith(base + '/statements') && statementResponse)
                return statementResponse(url, options);
            const data=String(url).endsWith('/details')?{balance,accountId,currency,creditLimit,openToBuy,privateField:'invented-private-value'}:{transactions:[]};
            return new Response(JSON.stringify(data),{status,headers:{'content-type':'application/json'}});
        }};
    context.window=context;
    vm.createContext(context);vm.runInContext(script,context);
    return {context,calls};
}
(async()=>{
    let e=environment();assert.deepEqual(Array.from(e.context.__gcAdvanzia.discover()),[id]);
    const data=await e.context.__gcAdvanzia.collect(id);
    assert.deepEqual(JSON.parse(data.balance), {balance:-12.34,creditLimit:5000,openToBuy:3201.07});
    assert.equal(data.bodies.length,1);
    const zero=await environment({creditLimit:'invalid',openToBuy:0}).context.__gcAdvanzia.collect(id);
    assert.deepEqual(JSON.parse(zero.balance), {balance:-12.34,openToBuy:0});
    assert(!JSON.stringify(data).includes('invented-private-value'));
    assert.equal(e.calls.length,2);
    for(const [url,options] of e.calls) {
        assert(url.startsWith(base+'/'));assert.equal(options.method,'GET');
        assert.equal(options.redirect,'error');assert.equal(options.credentials,'same-origin');
        assert(!('Authorization' in options.headers));
    }
    for(const status of [401,403]) {
        e=environment({status});e.context.__gcAdvanzia.discover();
        assert.equal((await e.context.__gcAdvanzia.collect(id)).error,'AUTH');
    }
    for(const settings of [{balance:null},{accountId:'00000000-0000-4000-8000-000000000002'},{currency:'USD'}]) {
        e=environment(settings);e.context.__gcAdvanzia.discover();
        assert.equal((await e.context.__gcAdvanzia.collect(id)).error,'BALANCE');
    }
    e=environment();assert.equal((await e.context.__gcAdvanzia.collect('not-a-card')).error,'ACCOUNT');assert.equal(e.calls.length,0);
    // The Gebührenfrei card portal runs the same hook, bound to its own origin (AdvanziaScripts.hook(for:)).
    const brandOrigin='https://mein.gebuhrenfrei.com';
    e=environment({origin:brandOrigin,script:hook.replaceAll('https://mein.advanzia.com',brandOrigin)});
    assert.deepEqual(Array.from(e.context.__gcAdvanzia.discover()),[]); // a request to the other portal names no card
    e.context.performance.getEntriesByType=()=>[{name:brandOrigin+base+'/transactions'}];
    assert.deepEqual(Array.from(e.context.__gcAdvanzia.discover()),[id]);
    assert.equal(JSON.parse((await e.context.__gcAdvanzia.collect(id)).balance).balance,-12.34);
    assert.equal(environment({origin:brandOrigin}).context.__gcAdvanzia,undefined);
    // Query parameters and /details must not prevent first-time account discovery.
    for(const suffix of ['/transactions?page=0','/details?refresh=true']) {
        e=environment();e.context.performance.getEntriesByType=()=>[{name:'https://mein.advanzia.com'+base+suffix}];
        assert.deepEqual(Array.from(e.context.__gcAdvanzia.discover()),[id]);
        assert.equal(JSON.parse((await e.context.__gcAdvanzia.collect(id)).balance).balance,-12.34);
    }
    // A persisted, validated account can be fetched before the portal repeats a request.
    e=environment();e.context.performance.getEntriesByType=()=>[];
    assert.equal(JSON.parse((await e.context.__gcAdvanzia.collect(id)).balance).balance,-12.34);
    for(const origin of ['https://id.advanzia.com','https://mein.advanzia.com.evil.invalid','http://mein.advanzia.com']) {
        e=environment({origin});assert.equal(e.context.__gcAdvanzia,undefined);assert.equal(e.calls.length,0);
    }

    const documentID = '00000000-0000-4000-8000-000000000022';
    const statementPath = base + '/statements';
    const pdf = Buffer.concat([Buffer.from('%PDF-1.7'), Buffer.alloc(50000, 0xf1)]);
    const jsonHeaders = {'content-type':'application/json; charset=utf-8'};
    const pdfHeaders = {'content-type':'application/pdf'};
    const listed = {statementId:documentID,fileReference:'fictional.pdf',forYear:2025,forMonth:2};
    e=environment({statementResponse:url => url === statementPath
        ? new Response(JSON.stringify([{...listed,other:'not exported'}]),{headers:jsonHeaders})
        : new Response(pdf,{headers:pdfHeaders})});
    let result = await e.context.__gcAdvanzia.statement(id, null);
    assert.deepEqual(JSON.parse(result.listing), [listed]);
    result = await e.context.__gcAdvanzia.statement(id, documentID);
    assert.deepEqual(Buffer.from(result.pdf,'base64'), pdf);
    assert.deepEqual(e.calls.map(x=>x[0]), [statementPath, statementPath+'/'+documentID]);
    for (const [,options] of e.calls) {
        assert.equal(options.method,'GET');
        assert.equal(options.credentials,'same-origin');
        assert.equal(options.redirect,'error');
        assert.equal(options.cache,'no-store');
        assert.equal(options.headers,undefined);
    }
    for (const [body,options,code] of [
        ['HTML',{headers:{'content-type':'text/html'}},'SCHEMA'],
        ['HTML',{headers:pdfHeaders},'SCHEMA'],
        [pdf,{status:206,headers:pdfHeaders},'HTTP'],
        [pdf,{status:403,headers:pdfHeaders},'AUTH'],
        [pdf,{headers:{...pdfHeaders,'content-length':String(9*1024*1024)}},'SIZE'],
        [Buffer.alloc(8*1024*1024+1),{headers:pdfHeaders},'SIZE'],
    ]) {
        e=environment({statementResponse:()=>new Response(body,options)});
        assert.equal((await e.context.__gcAdvanzia.statement(id,documentID)).error,code);
    }
    for (const body of ['invalid json','{}',JSON.stringify([{...listed,statementId:'../statement'}])]) {
        e=environment({statementResponse:()=>new Response(body,{headers:jsonHeaders})});
        assert.equal((await e.context.__gcAdvanzia.statement(id,null)).listing,undefined);
    }
    e=environment({statementResponse:()=>new Response('[]',{headers:jsonHeaders})});
    e.context.performance.getEntriesByType=()=>[
        {name:'https://mein.advanzia.com'+base+'/details'},
        {name:'https://mein.advanzia.com/api/accounts/'+documentID+'/details'},
    ];
    assert.equal((await e.context.__gcAdvanzia.statement(id,'../pdf')).error,'ACCOUNT');
    e.context.__gcAdvanzia.discover();
    assert.equal((await e.context.__gcAdvanzia.statement(id,null)).error,'ACCOUNT');
    assert.equal(e.calls.length,0);
    e=environment({statementResponse:(_,options)=>new Promise((_,reject)=>
        options.signal.addEventListener('abort',()=>reject(Error('cancelled')),{once:true}))});
    const outstanding=e.context.__gcAdvanzia.statement(id,documentID);
    e.context.__gcAdvanzia.cancel();
    assert.equal((await outstanding).error,'TIMEOUT');

    // Overnight savings portal: a separate API, the IBAN as identity and the
    // last 24 months from the deposit transaction range.
    const savingsHook = source.match(/static let tagesgeldHook = #"""\n([\s\S]*?)\n    """#/)[1];
    const savingsIban = 'LU620012345678901234';
    const savingsTransaction = {amount:-12.34,currency:'EUR',referenceNumber:'FICTIONAL-REF',text:'FICTIONAL TEXT',
        transactionCode:'1001',transactionDate:'2026-11-12T10:00:00',transactionDateTime:'2026-11-12T10:00:00',
        type:'debit',uniqueReference:'fictional-reference',privateField:'invented-private-value'};
    const savingsDetails = {advanziaIban:savingsIban,coreBankingAccountNumber:'0012345678901234',currencyIso3:'EUR',
        currentBalance:100.5,beneficiary:'FICTIONAL OWNER',advanziaBic:'FICTIONALBIC',status:'active',isBlocked:false,
        privateField:'invented-private-value'};
    function savingsEnvironment({origin='https://mein.advanziakonto.com',details=savingsDetails,status=200,statementResponse}={}) {
        const calls=[];
        const context={location:{origin,href:origin+'/'},URL,Request,Response,TextDecoder,AbortController,btoa,setTimeout,clearTimeout,
            XMLHttpRequest:class {open() {}},
            fetch:async (url,options)=>{
                calls.push([url,options]);
                if (status !== 200) return new Response('{}',{status,headers:{'content-type':'application/json'}});
                if (url === '/api/deposit/accounts/details')
                    return new Response(JSON.stringify(details),{headers:{'content-type':'application/json'}});
                if (String(url).startsWith('/api/deposit/transactions/'))
                    return new Response(JSON.stringify({transactions:[savingsTransaction]}),{headers:{'content-type':'application/json'}});
                if (statementResponse) return statementResponse(url, options);
                throw new Error('Unexpected request ' + url);
            }};
        context.window=context;
        vm.createContext(context);vm.runInContext(savingsHook,context);
        return {context,calls};
    }
    const flush=async()=>{for(let i=0;i<5;i++) await Promise.resolve();};
    let savings=savingsEnvironment(); await flush();
    assert.deepEqual(Array.from(savings.context.__gcAdvanzia.discover()),[savingsIban]);
    assert.equal(savings.context.__gcAdvanzia.openTransactions(),false);
    savings.calls.length=0;
    const savingsData=await savings.context.__gcAdvanzia.collect(savingsIban);
    assert.equal(savingsData.error,undefined);
    assert(!JSON.stringify(savingsData).includes('invented-private-value'));
    assert.equal(JSON.parse(savingsData.details).currentBalance,100.5);
    assert.equal(JSON.parse(savingsData.transactions).transactions.length,1);
    assert.equal(savings.calls.length,2);
    assert.equal(savings.calls[0][0],'/api/deposit/accounts/details');
    assert(/^\/api\/deposit\/transactions\/\d{4}\/\d{1,2}\/\d{4}\/\d{1,2}$/.test(savings.calls[1][0]));
    for (const [,options] of savings.calls) {
        assert.equal(options.method,'GET');assert.equal(options.credentials,'same-origin');
        assert.equal(options.redirect,'error');assert.equal(options.cache,'no-store');
        assert.equal(options.headers.Accept,'application/json');
    }
    savings=savingsEnvironment(); await flush();
    assert.equal((await savings.context.__gcAdvanzia.collect('LU580098765432109876')).error,'ACCOUNT');
    savings=savingsEnvironment({details:{...savingsDetails,currentBalance:'100.50'}}); await flush();
    assert.equal(JSON.parse((await savings.context.__gcAdvanzia.collect(savingsIban)).details).currentBalance,100.5);
    savings=savingsEnvironment({details:{...savingsDetails,currentBalance:null}}); await flush();
    assert.equal((await savings.context.__gcAdvanzia.collect(savingsIban)).error,'SCHEMA');
    for (const status of [401,403]) {
        savings=savingsEnvironment({status}); await flush();
        assert.equal((await savings.context.__gcAdvanzia.collect(savingsIban)).error,'AUTH');
    }
    for (const origin of ['https://id.advanziakonto.com','https://mein.advanziakonto.com.evil.invalid','http://mein.advanziakonto.com']) {
        savings=savingsEnvironment({origin}); await flush();
        assert.equal(savings.context.__gcAdvanzia,undefined);assert.equal(savings.calls.length,0);
    }
    const savingsStatementId='00000000-0000-4000-8000-000000000022';
    const savingsPdf=Buffer.concat([Buffer.from('%PDF-1.7'),Buffer.alloc(50000,0xf1)]);
    savings=savingsEnvironment({statementResponse:url=>url==='/api/deposit/statements'
        ? new Response(JSON.stringify([{statementId:savingsStatementId,fileReference:'fictional.pdf',forYear:2025,forMonth:2,type:'normal'}]),
            {headers:{'content-type':'application/json; charset=utf-8'}})
        : new Response(savingsPdf,{headers:{'content-type':'application/pdf'}})});
    await flush();
    const savingsListing=await savings.context.__gcAdvanzia.statement(savingsIban,null);
    assert.deepEqual(JSON.parse(savingsListing.listing),
        [{statementId:savingsStatementId,fileReference:'fictional.pdf',forYear:2025,forMonth:2}]);
    const savingsPdfResult=await savings.context.__gcAdvanzia.statement(savingsIban,savingsStatementId);
    assert.deepEqual(Buffer.from(savingsPdfResult.pdf,'base64'),savingsPdf);
    assert.equal((await savings.context.__gcAdvanzia.statement('LU580098765432109876',null)).error,'ACCOUNT');

    const loginSource=fs.readFileSync('GiroCrabApp/Sources/GiroCrabUI/AdvanziaLoginAutomation.swift','utf8');
    const methodScript=loginSource.match(/static let method = #"""\n([\s\S]*?)\n    """#/)[1];
    function option(text) {return {textContent:text,children:[],disabled:false,clicked:0,
        closest(){return this},getBoundingClientRect(){return {width:30}},click(){this.clicked++}}}
    function choose(method,options,origin='https://id.advanzia.com') {
        return vm.runInNewContext('(function(){'+methodScript+'})()',{
            location:{origin},method,document:{querySelectorAll:()=>options},getComputedStyle:()=>({cursor:'pointer'})});
    }
    let sms=option('SMS-Versand'),app=option('Advanzia App');
    assert.equal(choose('app',[sms,app]),true);assert.equal(app.clicked,1);assert.equal(sms.clicked,0);
    sms=option('SMS-Versand');app=option('Advanzia-App');
    assert.equal(choose('sms',[sms,app]),true);assert.equal(sms.clicked,1);assert.equal(app.clicked,0);
    assert.equal(choose('app',[option('Advanzia-App'),option('Advanzia App')]),false);
    assert.equal(choose('app',[app],'https://evil.invalid'),false);
    // Actual public option label; the device subtitle stays fictional.
    sms=option('SMS-Versand');app=option('Authentifizierung über App');
    assert.equal(choose('app',[sms,app]),true);assert.equal(app.clicked,1);assert.equal(sms.clicked,0);
    sms=option('SMS-Versand');app=option('Authentifizierung über App');
    assert.equal(choose('sms',[sms,app]),true);assert.equal(sms.clicked,1);assert.equal(app.clicked,0);
    assert.equal(choose('app',[option('Authentifizierung über App'),option('Advanzia App')]),false);
    const appRow=option('Authentifizierung über App Fiktives Testgerät');appRow.onclick=()=>{};
    const appTitle=option('Authentifizierung über App');appTitle.closest=()=>null;
    appTitle.parentElement=appRow;
    assert.equal(choose('app',[appTitle,appRow]),true);assert.equal(appRow.clicked,1);assert.equal(appTitle.clicked,0);

    const credentials=loginSource.match(/static let credentials = #"""\n([\s\S]*?)\n    """#/)[1];
    class Input { constructor(type,autocomplete,name){this.type=type;this.autocomplete=autocomplete;this.name=name;this.id='';this._value='';}
        set value(v){this._value=v} get value(){return this._value} dispatchEvent(){} }
    const otp=new Input('text','one-time-code','otp'),user=new Input('text','username','username'),pwd=new Input('password','current-password','password');
    const submit=option('Anmelden');submit.type='submit';
    assert.equal(vm.runInNewContext('(function(){'+credentials+'})()',{
        location:{origin:'https://id.advanzia.com'},username:'invented-user',password:'invented-password',HTMLInputElement:Input,Event:class{},
        document:{querySelectorAll:s=>s==='input'?[otp,user,pwd]:[submit]}}),true);
    assert.equal(user.value,'invented-user');assert.equal(pwd.value,'invented-password');assert.equal(otp.value,'');
    const passwordOTP=new Input('password','one-time-code','otp');
    assert.equal(vm.runInNewContext('(function(){'+credentials+'})()',{
        location:{origin:'https://id.advanzia.com'},username:'invented-user',password:'invented-password',HTMLInputElement:Input,Event:class{},
        document:{querySelectorAll:s=>s==='input'?[user,passwordOTP]:[submit]}}),false);
    assert.equal(passwordOTP.value,'');
    const authSource=fs.readFileSync('GiroCrabApp/Sources/GiroCrabUI/AdvanziaAuthentication.swift','utf8');
    const authScript=name=>authSource.match(new RegExp('static let '+name+' = #"""\\n([\\s\\S]*?)\\n    """#'))[1];
    function field(name='otp') {
        const input=new Input('text','one-time-code',name);
        input.disabled=false; input.getBoundingClientRect=()=>({width:100,height:25});
        input.closest=()=>({querySelectorAll:()=>[confirm]});
        return input;
    }
    const confirm=option('Bestätigen');confirm.type='submit';confirm.innerText='Bestätigen';
    confirm.getBoundingClientRect=()=>({width:100,height:25});
    function auth(name,fields,{origin='https://id.advanzia.com',code='123456',labels=[],alerts=[]}={}) {
        return vm.runInNewContext('(function(){'+authScript(name)+'})()',{
            location:{origin},code,HTMLInputElement:Input,Event:class{},
            document:{querySelectorAll:s=>s==='input'?fields:s.includes('alert')?alerts:labels}});
    }
    const smsField=field();
    assert.equal(auth('inspect',[smsField]),'sms');
    assert.equal(auth('submit',[smsField]),true);assert.equal(smsField.value,'123456');assert.equal(confirm.clicked,1);
    assert.equal(auth('submit',[smsField],{origin:'https://evil.invalid'}),false);
    assert.equal(auth('submit',[smsField],{code:'12;alert(1)'}),false);
    assert.equal(auth('submit',[field(),field()]),false);
    assert.equal(auth('inspect',[field(),field()]),'unknown');
    const loginPassword=field('password'); loginPassword.type='password';loginPassword.autocomplete='current-password';
    assert.equal(auth('inspect',[loginPassword]),'credentials');
    assert.equal(auth('submit',[loginPassword]),false);assert.equal(loginPassword.value,'');
    const appHint=option('Bitte bestätigen Sie die Anmeldung in der Advanzia-App');
    appHint.getBoundingClientRect=()=>({width:100,height:25});
    assert.equal(auth('inspect',[],{labels:[appHint]}),'app');
    const actualTitle=option('Authentifizierung über App');actualTitle.children=[option('App')];
    actualTitle.getBoundingClientRect=()=>({width:100,height:25});
    assert.equal(auth('inspect',[],{labels:[actualTitle]}),'method');
    assert.equal(auth('inspect',[],{labels:[actualTitle,appHint]}),'method');

    assert.equal(auth('inspect',[],{alerts:[appHint]}),'rejected');
    assert.equal(auth('inspect',[smsField],{origin:'https://evil.invalid'}),'unknown');
    console.log('Advanzia portal: offline API, discovery, SMS/app states, explicit code submission and origin isolation passed');
})().catch(e=>{console.error(e);process.exit(1)});
